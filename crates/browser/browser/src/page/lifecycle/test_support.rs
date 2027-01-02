//! Test fixtures over the engines' doors, without a Page, and the tests that
//! use them: a Document's style through its StyleEngine, its layout through
//! the DOM's layout-tree update and LayoutEngine::Layout, and Paint over the
//! resident result. They drive the same doors the Page's lifecycle
//! (`frame_step`) drives.
#![allow(non_snake_case)]
use style::testing::StyleEngineTesting as _;
use layout::lifecycle::PaintInputScope as _;
use dom::{DOMLayoutMutations, UserInteractionState, DOM};
use layout::lifecycle::{ScrollLayoutFallback, ScrollLayoutResult};
use layout::result::{LayoutResultHandle, PaintFragmentCursor};
use crate::PageHostEnvironment;
use layout::mutation::LayoutMutation;
use layout::values::FrameEnvironment;
use layout::LayoutEngine;
use std::sync::Arc;
use std::{cell::RefCell, rc::Rc};
use style::media_queries::{
    media_values_cached::MediaValuesCachedData,
    web_preferences::{HoverType, PointerType},
};
use webapi::dom_bindings::DOMBindingsHost;

/// A bare fixture frame: the default environment, no viewport facts beyond
/// its `width` x `height` layout size and no platform faces.
pub(crate) fn BareFixtureHost(width: f64, height: f64) -> PageHostEnvironment {
    PageHostEnvironment {
        memory_allocator: Default::default(),
        discardable_memory: Default::default(),
        code_cache: None,
        web_api: Default::default(),
        word_break: Arc::new(icu::intl::UnicodeWordBreakProvider),
        collation: None,
        font_services: platform::font::FontServices::default(),
        input: Default::default(),
        compositor: Default::default(),
        navigator_platform: Default::default(),
        execution_context: Default::default(),
        media: Default::default(),
        environment: FrameEnvironment::default(),
        layout_size: layout::values::Size { width, height },
        viewport: None,
        fonts: Vec::new().into(),
        // A fixed fine, hover-capable pointer and no touch screen, as
        // ui::ScopedSetPointerAndHoverTypesForTesting pins the host's
        // devices (ui/base/pointer/pointer_device.h).
        pointer_device: style::media_queries::web_preferences::PointerDeviceSettings {
            primary_pointer_type: PointerType::kPointerFineType,
            available_pointer_types: PointerType::kPointerFineType as i32,
            primary_hover_type: HoverType::kHoverHoverType,
            available_hover_types: HoverType::kHoverHoverType as i32,
            max_touch_points: 0,
        },
    }
}

/// The fixture frame's environment with its FontCache bound, as the Page's
/// `EnvironmentForDocument` binds the Document's FontCache.
pub(crate) fn FixtureFrameEnvironment(host: &PageHostEnvironment) -> Arc<FrameEnvironment> {
    Arc::new(FrameEnvironment {
        font_engine: Some(FixtureFontEngine(host)),
        ..host.environment.clone()
    })
}

/// The fixture frame's environment and LocalFrameView size reach its Layout
/// through the doors the Page uses (`SetFrameEnvironment`, `SetLayoutSize`).
/// Each door rejects an unchanged value.
pub(crate) fn ApplyFixtureEnvironment(
    engine: &mut LayoutEngine,
    document: &dom::Document,
    host: &PageHostEnvironment,
) {
    engine.UpdateFrame(layout::mutation::FrameUpdate::Input(
        document,
        LayoutMutation::SetFrameEnvironment(FixtureFrameEnvironment(host)),
    ));
    engine.UpdateFrame(layout::mutation::FrameUpdate::SetLayoutSize { available_size: host.layout_size, viewport: host.viewport });
}

/// Document::UpdateStyleAndLayoutTree's layout-tree stage over `owner`
/// with the fixture's environment `host`.
pub(crate) fn SynchronizeLayoutTreeWithEngine(
    engine: &mut LayoutEngine,
    owner: &mut DOM,
    interaction: &UserInteractionState,
    host: &PageHostEnvironment,
) {
    let mut heap_scope = foundation::LayoutHeapScope::new();
    heap_scope.DeferCollection();
    ApplyFixtureEnvironment(engine, owner.GetDocument(), host);
    owner.UpdateLayoutTree(engine, interaction);
}

/// The fixture's layout to PrePaint, returning a second owner of the
/// resident result.
pub(crate) fn LayoutPersistentDocument(
    engine: &mut LayoutEngine,
    owner: &mut DOM,
    interaction: &UserInteractionState,
    constraints: &PageHostEnvironment,
) -> LayoutResultHandle {
    LayoutDocumentWithEngine(engine, owner, interaction, constraints);
    engine
        .WithPaintInput(|input| input.Handle().clone()).unwrap()
}

pub(crate) fn LayoutDocumentWithEngine(
    engine: &mut LayoutEngine,
    owner: &mut DOM,
    interaction: &UserInteractionState,
    constraints: &PageHostEnvironment,
) {
    LayoutDocumentWithEngineAtStage(
        engine,
        owner,
        interaction,
        constraints,
        layout::lifecycle::LayoutUpdateKind::Paint,
    );
}

pub(crate) fn LayoutDocumentWithEngineAtStage(
    engine: &mut LayoutEngine,
    owner: &mut DOM,
    interaction: &UserInteractionState,
    constraints: &PageHostEnvironment,
    purpose: layout::lifecycle::LayoutUpdateKind,
) -> bool {
    let mut heap_scope = foundation::LayoutHeapScope::new();
    SynchronizeLayoutTreeWithEngine(engine, owner, interaction, constraints);
    let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
    let result = engine.Layout();
    let mut updated = result.updated;
    if !result.font_pending && purpose == layout::lifecycle::LayoutUpdateKind::Paint {
        updated |= engine.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint).paint;
    }
    heap_scope.DeferCollection();
    updated
}

pub(crate) fn LayoutPersistentScrollDocument(
    engine: &mut LayoutEngine,
    owner: &mut DOM,
    constraints: &PageHostEnvironment,
    scrollers: &[u64],
    scroll_only: bool,
) -> bool {
    LayoutPersistentScrollDocumentWithMode(engine, owner, constraints, scrollers, scroll_only)
        .update
        .is_some()
}

/// The scroll step of the frame's layout for `scrollers`, whose resident
/// PaintLayerScrollableAreas already took their offsets, with
/// CullRectUpdater's admission over the resident result.
pub(crate) fn LayoutPersistentScrollDocumentWithMode(
    engine: &mut LayoutEngine,
    owner: &mut DOM,
    constraints: &PageHostEnvironment,
    scrollers: &[u64],
    scroll_only: bool,
) -> ScrollLayoutResult {
    use paint::registry::pre_paint::{CullRectUpdater, ICullRectUpdater};
    let updater = CullRectUpdater;
    let admission = {
        let _document_lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
        engine.WithPaintInput(|result| {
            let refresh_cull_rect = scrollers.iter().any(|&id| {
                let (Some(scroller), Some(offset)) =
                    (result.ScrollerPaintCursor(id), engine.Query().ScrollOffset(id))
                else {
                    return false;
                };
                updater.HasScrolledEnough(
                    &scroller,
                    scroller.DocumentResources().map(|resources| &**resources),
                    offset,
                )
            });
            let all_resident = scrollers.iter().all(|&id| result.HasLayoutObjectForNode(id));
            (refresh_cull_rect, all_resident)
        })
    };
    let Some((refresh_cull_rect, all_resident)) = admission else {
        return ScrollLayoutResult::Refused(ScrollLayoutFallback::NoResidentResult);
    };
    let style_impact = owner.GetDocument().Query().StyleImpact();
    if style_impact.layout || style_impact.reattach {
        return ScrollLayoutResult::Refused(ScrollLayoutFallback::LayoutStyleImpact);
    }
    if !all_resident {
        return ScrollLayoutResult::Refused(ScrollLayoutFallback::ScrollerNotResident);
    }
    let mut heap_scope = foundation::LayoutHeapScope::new();
    heap_scope.DeferCollection();
    if !scroll_only {
        ApplyFixtureEnvironment(engine, owner.GetDocument(), constraints);
    }
    let mut result = ScrollLayoutResult::Refused(ScrollLayoutFallback::NoResidentResult);
    engine.UpdateFrame(layout::mutation::FrameUpdate::ScrollPaint {
        document: owner.GetDocument(),
        offset_only: scroll_only,
        refresh_cull_rect,
        result: &mut result,
    });
    result
}

thread_local! {
    /// The fixture thread's FontCaches, one per platform face catalog, so
    /// the fixture's Style and Layout share one FontCache by identity as a
    /// Page's Document does.
    static FIXTURE_FONT_CACHES: RefCell<Vec<(font_engine::description::FontFaceCatalog, font_engine::FontEngineHandle)>> =
        RefCell::new(Vec::new());
}

/// The fixture's FontCache: `host`'s FontEngine, or the thread's one over
/// its font catalog.
pub(crate) fn FixtureFontEngine(host: &PageHostEnvironment) -> font_engine::FontEngineHandle {
    if let Some(engine) = host.environment.font_engine.clone() {
        return engine;
    }
    FIXTURE_FONT_CACHES.with(|caches| {
        let mut caches = caches.borrow_mut();
        if let Some((_, engine)) = caches.iter().find(|(fonts, _)| fonts.ptr_eq(&host.fonts)) {
            return engine.clone();
        }
        let mut engine = font_engine::FontEngine::new(
            font_engine::mutation::FontContextVersion::default(),
            host.environment.font_components.clone(),
        );
        engine
            .Apply(font_engine::mutation::FontMutation::SetFaces(
                host.fonts.iter().cloned().collect(),
            ))
            .expect("fixture font catalog");
        let engine = font_engine::FontEngineHandle::new(engine);
        caches.push((host.fonts.clone(), engine.clone()));
        engine
    })
}

/// MediaValues for the fixture frame `constraints` describes.
pub(crate) fn MediaValuesForLayout(
    constraints: &PageHostEnvironment,
    preferred_color_scheme: style::PreferredColorScheme,
    forced_colors: style::media_queries::forced_colors::ForcedColors,
) -> MediaValuesCachedData {
    MediaValuesCachedData::FromFrame(&FixtureMediaFacts(
        constraints,
        preferred_color_scheme,
        forced_colors,
    ))
}

/// The fixture frame's media facts: its layout size and viewport under the
/// environment of `constraints`.
fn FixtureMediaFacts(
    constraints: &PageHostEnvironment,
    preferred_color_scheme: style::PreferredColorScheme,
    forced_colors: style::media_queries::forced_colors::ForcedColors,
) -> style::media_queries::FrameMediaFacts {
    super::frame_environment::MediaFactsForLayoutSize(
        constraints.layout_size,
        constraints.viewport,
        &constraints.environment,
        preferred_color_scheme,
        forced_colors,
        constraints.pointer_device,
    )
}

type FixtureStyle = (Rc<RefCell<style::StyleEngine>>, Rc<style::embedder::StyleEnvironment>);

thread_local! {
    /// Each fixture Document's one StyleEngine (Document::GetStyleEngine:
    /// created with the Document and kept across its style updates, so its
    /// active sheets, RuleSets and invalidation state carry from one update
    /// to the next as a Page's DocumentEngines keeps them), keyed by the
    /// Document's process-unique arena identity.
    static FIXTURE_STYLE_ENGINES: RefCell<std::collections::HashMap<dom::Node, FixtureStyle>> =
        RefCell::new(std::collections::HashMap::new());
}

pub(crate) fn FixtureStyleStats(owner: &DOM) -> style::mutation::StyleUpdateStats {
    FIXTURE_STYLE_ENGINES.with(|engines| {
        engines.borrow()[&owner.GetDocument().RootHandle()].0.borrow().Query().StyleStats()
    })
}

/// The fixture Document's StyleEngine, created by `create` on its first
/// style update.
pub(crate) fn FixtureStyleEngine(
    owner: &mut DOM,
    fonts: impl FnOnce() -> Option<font_engine::FontEngineHandle>,
) -> FixtureStyle {
    let document = owner.GetDocument().RootHandle();
    FIXTURE_STYLE_ENGINES.with(|engines| {
        engines
            .borrow_mut()
            .entry(document)
            .or_insert_with(|| {
                let inputs = Rc::new(style::embedder::StyleEnvironment::default());
                let engine = if let Some(fonts) = fonts() {
                    let cache = Rc::new(std::cell::OnceCell::from(fonts));
                    style::StyleEngine::for_document_with_fonts(
                        std::rc::Rc::new(icu_text::UnicodeProvider),
                        owner, inputs.clone(),
                        Rc::new(crate::FontMetricsEngine::new(cache.clone())),
                        Rc::new(crate::TextMeasurementEngine::new(cache)),
                    )
                } else {
                    style::StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), owner, inputs.clone(), Default::default())
                };
                (Rc::new(RefCell::new(engine)), inputs)
            })
            .clone()
    })
}

// cpp: browser/browser.cc:1748-1758
// The Document's StyleEngine (created on its first update) over the
// fixture's constraints, through the same doors the Page uses: the
// Document's CSSFontSelector over its FontCache and the frame's media facts,
// which the engine ignores when unchanged.
pub(crate) fn ResolveLayoutStyles(
    owner: &mut DOM,
    constraints: &PageHostEnvironment,
) -> Rc<RefCell<style::StyleEngine>> {
    let mut heap_scope = foundation::LayoutHeapScope::new();
    let (engine, inputs) = FixtureStyleEngine(owner, || Some(FixtureFontEngine(constraints)));
    {
        let mut engine = engine.borrow_mut();
        let facts = FixtureMediaFacts(
            constraints,
            style::PreferredColorScheme::kLight,
            style::media_queries::forced_colors::ForcedColors::kNone,
        );
        inputs.SetFrameMedia(&facts);
        engine
            .RecalcStyleForDocument(owner)
            .unwrap_or_else(|error| panic!("StyleEngine update failed: {error}"));
    }
    heap_scope.DeferCollection();
    engine
}

// cpp: browser/browser.cc:641-641,1748-1758
// Source computed-style resolution on the same DOM arena the script runtime
// uses; this callback computes current styles on demand.
pub(crate) fn CreateStyleBindingsHost(
    document: Rc<RefCell<DOM>>,
    environment: MediaValuesCachedData,
) -> DOMBindingsHost {
    let inputs = Rc::new(style::embedder::StyleEnvironment::default());
    inputs.SetMedia(environment);
    let engine = style::StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &*document.borrow(), inputs, Default::default());
    let engine = RefCell::new(engine);
    DOMBindingsHost {
        update_style: Some(Box::new(move |node: dom::Node| {
            let mut heap_scope = foundation::LayoutHeapScope::new();
            let mut owner = document.borrow_mut();
            let mut engine = engine.borrow_mut();
            engine
                .RecalcStyleForDocument(&mut *owner)
                .unwrap_or_else(|error| panic!("StyleEngine update failed: {error}"));
            if let Some(element) = node.AsElement(owner.GetDocument()) {
                engine
                    .EnsureElementStyle(&mut *owner, element)
                    .unwrap_or_else(|error| panic!("computed style ensure failed: {error}"));
            }
            heap_scope.DeferCollection();
        })),
        ..Default::default()
    }
}

/// LocalFrameView::UpdateLifecyclePhases up to kPaintClean over the
/// engine's resident LayoutView result, with a new PaintEngine (no paint
/// cache), as the Page's paint step runs it.
pub(crate) fn PaintCurrentLayout(
    engine: &LayoutEngine,
    document: &layout::lifecycle::LayoutDocument,
) -> Arc<paint::artifact::PaintArtifact> {
    engine.WithPaintInput(|layout| {
        let _svg_resources = engine.Query().SVGResourceQueryScope();
        let mut paint_engine = paint::PaintEngine::default();
        paint_engine
            .Update(
                paint::PaintUpdateInput {
                    layout,
                    dom: document,
                    frames: None,
                    editing: Default::default(),
                    lifecycle: None,
                    document: None,
                },
                paint::Until::Paint,
            )
            .output
            .expect("Until::Paint commits")
            .IntoArtifact()
    }).expect("Paint requires a published LayoutView")
}

/// Paint the resident result and rasterize it onto a transparent target.
pub(crate) fn RasterizeCurrentLayout(
    engine: &LayoutEngine,
    document: &layout::lifecycle::LayoutDocument,
    width: u32,
    height: u32,
) -> Vec<u8> {
    crate::paint_artifact_raster::RasterizePaintArtifactTransparent(
        &PaintCurrentLayout(engine, document),
        width,
        height,
    )
}

/// Element::getClientRects for `node_id` over the resident result.
pub(crate) fn ClientRects(
    engine: &LayoutEngine,
    document: &layout::lifecycle::LayoutDocument,
    node_id: u64,
) -> Vec<paint::artifact::PaintRect> {
    let _lease = layout::lifecycle::DocumentLease::new(document);
    engine.WithPaintInput(|layout| {
        paint::testing::FragmentClientRectsByNode(layout.PaintCursor())
            .remove(&node_id)
            .unwrap_or_default()
    }).expect("client rects require a published LayoutView")
}

/// The first fragment in paint-tree pre-order whose LayoutObject's node
/// is `node_id`.
pub(crate) fn FindFragment(
    root: PaintFragmentCursor<'_>,
    node_id: u64,
) -> Option<PaintFragmentCursor<'_>> {
    if root
        .PaintDataOption()
        .is_some_and(|data| data.ViewNodeId() == node_id)
    {
        return Some(root);
    }
    root.Children().find_map(|child| FindFragment(child, node_id))
}

// cpp: browser/browser.cc:641-648,932-939
// The callback adapter measures on demand. Page's mutation-invalidated cache
// will own these same inputs; no cached snapshot is used by this adapter.
#[cfg(test)]
pub(crate) fn CreateLayoutBindingsHost(
    document: Rc<RefCell<DOM>>,
    constraints: Rc<RefCell<PageHostEnvironment>>,
    interaction: Rc<RefCell<UserInteractionState>>,
) -> DOMBindingsHost {
    let resolve_document = document.clone();
    let resolve_constraints = constraints.clone();
    let geometry_document = document.clone();
    let metric_document = document.clone();
    let grid_document = document.clone();
    let geometry_constraints = constraints.clone();
    let engine = Rc::new(RefCell::new(crate::LayoutEngine::new(
        &crate::CreateLayoutRegistry(),
    )));
    let measure = Rc::new(move || {
        let constraints = constraints.borrow();
        let mut document = document.borrow_mut();
        ResolveLayoutStyles(&mut document, &constraints);
        let mut layout = engine.borrow_mut();
        crate::page::lifecycle::test_support::LayoutDocumentWithEngineAtStage(
            &mut layout,
            &mut document,
            &interaction.borrow(),
            &constraints,
            layout::lifecycle::LayoutUpdateKind::Layout,
        );
        drop(layout);
        engine.clone()
    });
    let geometry = measure.clone();
    let grid = measure.clone();
    DOMBindingsHost {
        update_style: Some(Box::new(move |node: dom::Node| {
            let mut document = resolve_document.borrow_mut();
            let constraints = resolve_constraints.borrow();
            let engine = ResolveLayoutStyles(&mut document, &constraints);
            if let Some(element) = node.AsElement(document.GetDocument()) {
                engine
                    .borrow_mut()
                    .EnsureElementStyle(&mut *document, element)
                    .unwrap_or_else(|error| panic!("computed style ensure failed: {error}"));
            }
        })),
        read_grid_tracks: Some(Box::new(move |element, direction| {
            let layout = grid();
            let _lease = layout::lifecycle::HeldDocumentLease::TryNew(&grid_document);
            let layout = layout.borrow();
            let output = layout.Query().Output()?;
            output.Node(element.Id())?.GridTracksForComputedStyle(direction)
        })),
        read_metric: Some(Box::new(move |element: dom::Element, name: &str| {
            let id = element.Id();
            let layout = measure();
            let _document_lease =
                layout::lifecycle::HeldDocumentLease::TryNew(&metric_document);
            let layout = layout.borrow();
            let metric = layout::result::LayoutMetric::try_from(name).ok()?;
            layout
                .Query().Output()?
                .Node(id)
                .map_or(Some(0.), |node| node.Metric(metric))
        })),
        read_geometry: Some(Box::new(move |element: dom::Element, result| {
            let id = element.Id();
            let layout = geometry();
            let layout = layout.borrow();
            let frame_layout_zoom = geometry_constraints.borrow().environment.layout_zoom_factor as f32;
            let standardized_browser_zoom = geometry_document
                .borrow()
                .GetDocument()
                .StandardizedBrowserZoomEnabled();
            let _document_lease =
                layout::lifecycle::HeldDocumentLease::TryNew(&geometry_document);
            if let Some(node) = layout.Query().Output().and_then(|output| output.Node(id)) {
                crate::page::frame_dom_host::ReadElementGeometry(
                    node,
                    frame_layout_zoom,
                    standardized_browser_zoom,
                    result,
                );
            }
        })),
        ..Default::default()
    }
}

#[cfg(test)]
mod layout_tests {
    use layout::mutation::ScrollUpdate;
    use layout_style::style::scroll_enums::mojom::blink::ScrollType;
    use super::*;
    use dom::persistent_document::DOMNodeType;
    use layout::result::PaintFragmentCursor;
    use layout::testing::LayoutObject;

    fn resolve(owner: &mut DOM) {
        resolve_for(owner, 800, 600);
    }
    fn resolve_for(owner: &mut DOM, width: u32, height: u32) {
        crate::page::lifecycle::test_support::ResolveLayoutStyles(
            owner,
            &crate::CreatePageHostEnvironment(width, height),
        );
    }
    fn dom_id(owner: &DOM, name: &str) -> usize {
        (0..owner.GetDocument().NodeCount())
            .find(|&i| {
                owner
                    .GetDocument()
                    .Node(i)
                    .FindAttribute("id")
                    .is_some_and(|a| a.value == name)
            })
            .unwrap()
    }
    fn native(root: *mut LayoutObject, id: u64) -> *mut LayoutObject {
        let mut object = root;
        while !object.is_null() {
            if unsafe { &*object }
                .DOMNodeHandle()
                .is_some_and(|node| node.Id() == id)
            {
                return object;
            }
            object = unsafe { &*object }.NextInPreOrder(root);
        }
        std::ptr::null_mut()
    }
    fn cached(root: *mut LayoutObject) -> *const layout::result::LayoutResult {
        let b = foundation::DynamicTo::<layout::testing::LayoutBox>(root);
        unsafe { &*b }.GetLayoutResult(0)
    }
    fn fragment(root: &LayoutResultHandle, id: u64) -> PaintFragmentCursor<'_> {
        FindFragment(PaintFragmentCursor::FromHandle(root), id).expect("fragment for DOM node")
    }

    #[test]
    fn phased_scroll_refreshes_cull_projection_at_hysteresis_boundary() {
        crate::test_thread::run(|| {
            use layout::values::Offset;

            let mut engine = LayoutEngine::new(&crate::CreateLayoutRegistry());
            let mut owner = html_parser::html_parser::ParseHTML(
                "<html><body><div id=s style='height:100px;overflow:scroll'><div style='height:3000px;background:red'></div></div></body></html>",
            );
            resolve(&mut owner);
            let cs = crate::CreatePageHostEnvironment(320, 200);
            let mut fragments = LayoutPersistentDocument(
                &mut engine,
                &mut owner,
                &UserInteractionState::default(),
                &cs,
            );
            owner.DidCommitPaint();
            let index = dom_id(&owner, "s");
            let id = owner.GetDocument().Node(index).Id();
            let origin = fragment(&fragments, id).paint.LastCullRectUpdateScrollPosition();
            let offset = Offset { x: 0.0, y: 700.0 };
            engine.UpdateScroll(ScrollUpdate::Offset(id, offset, ScrollType::kProgrammatic));

            assert_eq!(
                LayoutPersistentScrollDocumentWithMode(&mut engine, &mut owner, &cs, &[id], true),
                ScrollLayoutResult::Refreshed(ScrollLayoutFallback::CullRectRefresh)
            );
            assert_eq!(fragment(&fragments, id).paint.ScrollOffset(), offset);
            assert_eq!(
                fragment(&fragments, id).paint.LastCullRectUpdateScrollPosition(),
                Some(offset),
                "active PrePaint refreshes cull data once hysteresis is crossed"
            );
            assert_ne!(origin, Some(offset));
        });
    }

    #[test]
    fn engine_owns_tree_after_document_release() {
        crate::test_thread::run(|| {
            let mut owner = html_parser::html_parser::ParseHTML(
                "<html><body><div style='display:block;width:80px;height:30px'></div></body></html>",
            );
            resolve(&mut owner);
            let mut engine = LayoutEngine::new(&crate::CreateLayoutRegistry());
            let cs = crate::CreatePageHostEnvironment(320, 200);
            ApplyFixtureEnvironment(&mut engine, owner.GetDocument(), &cs);
            let interaction = UserInteractionState::default();
            let root =
                crate::test_thread::BuildDOMProjection(&mut owner, &interaction, &mut engine);
            // With nothing pending, Document::UpdateStyleAndLayoutTree
            // attaches nothing; request the whole-document AttachLayoutTree
            // so Layout reconciles the unchanged DOM against its tree.
            owner.InvalidateLayout();
            let same_root =
                crate::test_thread::BuildDOMProjection(&mut owner, &interaction, &mut engine);
            assert_eq!(root, same_root);
            let stats = layout::testing::ResidentLayoutTree(engine.Query()).unwrap().UpdateStats();
            assert!(stats.reused >= 3, "{stats:?}");
            assert_eq!((stats.created, stats.updated, stats.removed), (0, 0, 0));
            // Document no longer roots native objects. Engine independently
            // keeps the input tree and its constraints alive through GC/Layout.
            // Layout reads the live Document through its call-scoped lease
            // (LayoutObject::GetNode), so the Document outlives the Update,
            // as Blink's Document outlives its LayoutView.
            foundation::CollectLayoutHeapForTesting();
            assert_eq!(
                layout::testing::ResidentLayoutTree(engine.Query()).unwrap().Root() as *const LayoutObject,
                root.cast_const()
            );
            {
                let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
                engine.Layout();
                engine.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint);
            }
            assert_eq!(engine.Fragments().unwrap().Root().unwrap().Size().width.ToDouble(), 320.0);
            assert!(!layout::testing::ResidentLayoutTree(engine.Query())
                .unwrap()
                .Root()
                .SlowFirstChild()
                .is_null());
        });
    }

    #[test]
    fn identical_constraints_reuse_layout_clean_projection() {
        crate::test_thread::run(|| {
            let mut owner = html_parser::html_parser::ParseHTML(
                "<html><body><div style='display:block;width:80px;height:30px'></div></body></html>",
            );
            resolve_for(&mut owner, 320, 200);
            let mut engine = LayoutEngine::new(&crate::CreateLayoutRegistry());
            let constraints = crate::CreatePageHostEnvironment(320, 200);
            let interaction = UserInteractionState::default();

            assert!(LayoutDocumentWithEngineAtStage(
                &mut engine,
                &mut owner,
                &interaction,
                &constraints,
                layout::lifecycle::LayoutUpdateKind::Layout,
            ));
            // The measurement door exposes resident geometry without PrePaint.
            // Repeating it must preserve the fragment used by the later upgrade.
            let mut heap = foundation::LayoutHeapScope::new();
            heap.DeferCollection();
            assert!(engine.Fragments().is_none());
            let root = {
                let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
                let query = engine.Query();
                let output = query.Output().unwrap();
                std::ptr::from_ref(output.FragmentRoot().unwrap().PhysicalFragment().unwrap())
            };
            let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
            assert!(!engine.Layout().updated);
            assert!(engine.Fragments().is_none());
            assert!(engine.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint).paint);
            assert!(engine.WithPaintInput(|input| std::ptr::eq(root, input.FragmentRoot())).unwrap());
            drop(_lease);
            drop(heap);
            let first = engine.WithPaintInput(|input| input.Handle().clone()).unwrap();
            owner.DidCommitPaint();

            assert!(!LayoutDocumentWithEngineAtStage(
                &mut engine,
                &mut owner,
                &interaction,
                &constraints,
                layout::lifecycle::LayoutUpdateKind::Paint,
            ));
            let second = engine.WithPaintInput(|input| input.Handle().clone()).unwrap();
            assert!(
                first.PtrEq(&second),
                "layout-clean lifecycle must retain the published native result"
            );
        });
    }

    #[test]
    fn scroll_layout_entry_retains_result_and_matches_fresh_layout() {
        crate::test_thread::run(|| {
            use layout::values::Offset;

            let mut engine = LayoutEngine::new(&crate::CreateLayoutRegistry());
            let mut owner=html_parser::html_parser::ParseHTML("<html><body style='margin:0'><div id=s style='width:100px;height:40px;overflow:hidden;zoom:80%'><div style='width:200px;height:120px;background:red'>scrolling text</div></div></body></html>");
            let cs = crate::CreatePageHostEnvironment(320, 200);
            crate::page::lifecycle::test_support::ResolveLayoutStyles(&mut owner, &cs);
            let registry = crate::CreateLayoutRegistry();
            let mut fragments = LayoutPersistentDocument(
                &mut engine,
                &mut owner,
                &UserInteractionState::default(),
                &cs,
            );
            owner.DidCommitPaint();
            let index = dom_id(&owner, "s");
            let id = owner.GetDocument().Node(index).Id();

            let root =
                layout::testing::ResidentLayoutTree(engine.Query()).unwrap().Root() as *const LayoutObject as *mut LayoutObject;
            let before = cached(root);
            let object = native(root, id);
            let object_result = cached(object);
            for offset in [
                Offset { x: 25.0, y: 30.0 },
                Offset { x: 100.0, y: 80.0 },
                Offset::default(),
            ] {
                engine.UpdateScroll(ScrollUpdate::Offset(id, offset, ScrollType::kProgrammatic));
                assert!(LayoutPersistentScrollDocument(
                    &mut engine,
                    &mut owner,
                    &cs,
                    &[id],
                    false,
                ));
                assert_eq!(
                    before,
                    cached(root),
                    "layout entry must reuse root geometry"
                );
                assert_eq!(
                    object_result,
                    cached(object),
                    "scroller geometry remains valid"
                );
                assert_eq!(fragment(&fragments, id).paint.ScrollOffset(), offset);
                let mut fresh_engine = LayoutEngine::new(&registry);
                LayoutPersistentDocument(
                    &mut fresh_engine,
                    &mut owner,
                    &UserInteractionState::default(),
                    &cs,
                );
                // The fresh tree's area owns its offset; scroll it, then lay
                // out again as the Page's lifecycle would.
                fresh_engine.UpdateScroll(ScrollUpdate::Offset(id, offset, ScrollType::kProgrammatic));
                LayoutPersistentDocument(
                    &mut fresh_engine,
                    &mut owner,
                    &UserInteractionState::default(),
                    &cs,
                );
                assert!(
                    RasterizeCurrentLayout(&engine, owner.GetDocument(), 320, 200)
                        == RasterizeCurrentLayout(&fresh_engine, owner.GetDocument(), 320, 200),
                    "scroll paint must match complete fresh layout"
                );
            }
        });
    }

    #[test]
    fn positioned_scroll_descendants_refresh_paint_properties() {
        crate::test_thread::run(|| {
            use layout::values::Offset;
            for position in ["sticky", "fixed", "absolute"] {
                let mut engine = LayoutEngine::new(&crate::CreateLayoutRegistry());
                let mut owner=html_parser::html_parser::ParseHTML(&format!("<html><body><div id=s style='height:40px;overflow:scroll'><div style='position:{position};top:0;height:20px'></div><div style='height:200px'></div></div></body></html>"));
                resolve(&mut owner);
                let cs = crate::CreatePageHostEnvironment(320, 200);
                LayoutPersistentDocument(
                    &mut engine,
                    &mut owner,
                    &UserInteractionState::default(),
                    &cs,
                );
                owner.DidCommitPaint();
                let index = dom_id(&owner, "s");
                let id = owner.GetDocument().Node(index).Id();
                let offset = Offset { x: 0.0, y: 10.0 };
                engine.UpdateScroll(ScrollUpdate::Offset(id, offset, ScrollType::kProgrammatic));
                assert!(
                    LayoutPersistentScrollDocument(
                        &mut engine,
                        &mut owner,
                        &cs,
                        &[id],
                        false,
                    ),
                    "{position} refreshes paint properties through the layout entry"
                );
                let after = LayoutPersistentDocument(
                    &mut engine,
                    &mut owner,
                    &UserInteractionState::default(),
                    &cs,
                );
                assert_eq!(fragment(&after, id).paint.ScrollOffset(), offset);
            }
        });
    }

    #[test]
    fn scroll_metadata_reuses_layout_with_positioned_and_floating_descendants() {
        crate::test_thread::run(|| {
            use layout::values::Offset;

            for placement in [
                "position:fixed;top:12px",
                "position:absolute;top:12px",
                "position:sticky;top:12px",
                "float:left",
            ] {
                for root_scroll in [false, true] {
                    let mut engine = LayoutEngine::new(&crate::CreateLayoutRegistry());
                    let mut owner = html_parser::html_parser::ParseHTML(&format!("<html><body style='margin:0'><div id=s style='position:relative;width:180px;height:80px;overflow:scroll;background:white'><div id=p style='{placement};width:40px;height:25px;background:blue'></div><svg width='10' height='10'><rect width='10' height='10' fill='blue'/></svg><div style='width:220px;height:350px;background:red'>text</div></div><div style='height:600px;background:green'></div></body></html>"));
                    resolve(&mut owner);
                    let cs = crate::CreatePageHostEnvironment(320, 200);
                    let registry = crate::CreateLayoutRegistry();
                    let mut persistent = LayoutPersistentDocument(
                        &mut engine,
                        &mut owner,
                        &UserInteractionState::default(),
                        &cs,
                    );

                    let root = layout::testing::ResidentLayoutTree(engine.Query()).unwrap().Root() as *const LayoutObject
                        as *mut LayoutObject;
                    let index = if root_scroll {
                        (0..owner.GetDocument().NodeCount())
                            .find(|&i| {
                                owner.GetDocument().Node(i).Id()
                                    == unsafe { &*root }.DOMNodeHandle().unwrap().Id()
                            })
                            .unwrap()
                    } else {
                        dom_id(&owner, "s")
                    };
                    let scroller_id = owner.GetDocument().Node(index).Id();
                    let before = cached(root);
                    for (step, offset) in [
                        Offset { x: 0.0, y: 20.0 },
                        Offset { x: 15.0, y: 60.0 },
                        Offset::default(),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        engine.UpdateScroll(ScrollUpdate::Offset(scroller_id, offset, ScrollType::kProgrammatic));
                        // The full normal lifecycle still synchronizes the tree and calls Layout.
                        if step == 0 {
                            persistent = LayoutPersistentDocument(
                                &mut engine,
                                &mut owner,
                                &UserInteractionState::default(),
                                &cs,
                            );
                        } else {
                            owner.DidCommitPaint();
                            assert!(LayoutPersistentScrollDocument(
                                &mut engine,
                                &mut owner,
                                &cs,
                                &[scroller_id],
                                true,
                            ));
                        }
                        assert_eq!(
                            before,
                            cached(root),
                            "scroll must retain box geometry: {placement}, root={root_scroll}"
                        );
                        assert_eq!(
                            fragment(&persistent, scroller_id).paint.ScrollOffset(),
                            offset
                        );
                        let mut fresh_engine = LayoutEngine::new(&registry);
                        LayoutPersistentDocument(
                            &mut fresh_engine,
                            &mut owner,
                            &UserInteractionState::default(),
                            &cs,
                        );
                        // The fresh tree's area owns its offset; scroll it,
                        // then lay out again as the Page's lifecycle would.
                        fresh_engine.UpdateScroll(ScrollUpdate::Offset(scroller_id, offset, ScrollType::kProgrammatic));
                        LayoutPersistentDocument(
                            &mut fresh_engine,
                            &mut owner,
                            &UserInteractionState::default(),
                            &cs,
                        );
                        let left = RasterizeCurrentLayout(&engine, owner.GetDocument(), 320, 200);
                        let right =
                            RasterizeCurrentLayout(&fresh_engine, owner.GetDocument(), 320, 200);
                        assert!(left == right, "fresh pixels differ: {placement}, root={root_scroll}, offset={offset:?}, differing bytes={}", left.iter().zip(&right).filter(|(a,b)| a!=b).count());
                    }
                }
            }
        });
    }

    #[test]
    fn paint_color_update_reuses_geometry_and_matches_fresh_pixels() {
        crate::test_thread::run(|| {
            use dom::persistent_document::DOMAttribute;

            let mut engine = LayoutEngine::new(&crate::CreateLayoutRegistry());
            let mut owner = html_parser::html_parser::ParseHTML("<html><body><div id=a style='width:80px;height:30px;background-color:blue;color:black'>hello</div></body></html>");
            resolve(&mut owner);
            let registry = crate::CreateLayoutRegistry();
            let _factories =
                layout::testing::LayoutObjectFactoryScope::new(
                    &registry.objects,
                );
            let cs = crate::CreatePageHostEnvironment(320, 200);
            LayoutPersistentDocument(
                &mut engine,
                &mut owner,
                &UserInteractionState::default(),
                &cs,
            );
            // The resident result is live: paint it before the mutation.
            let before = RasterizeCurrentLayout(&engine, owner.GetDocument(), 320, 200);
            let root =
                layout::testing::ResidentLayoutTree(engine.Query()).unwrap().Root() as *const LayoutObject as *mut LayoutObject;
            let a = dom_id(&owner, "a");
            let id = owner.GetDocument().Node(a).Id();
            let object = native(root, id);
            let result = cached(object);
            let root_result = cached(root);
            owner.GetDocumentMut().SetAttribute(
                a,
                DOMAttribute {
                    local_name: "style".into(),
                    value: "width:80px;height:30px;background-color:red;color:green".into(),
                    ..Default::default()
                },
            );
            resolve(&mut owner);
            let persistent = LayoutPersistentDocument(
                &mut engine,
                &mut owner,
                &UserInteractionState::default(),
                &cs,
            );
            assert_eq!(object, native(root, id));
            assert_eq!(
                result,
                cached(object),
                "a color change must retain geometry"
            );
            assert_eq!(
                root_result,
                cached(root),
                "root geometry must also be retained"
            );

            let mut fresh_engine = LayoutEngine::new(&registry);
            let fresh = LayoutPersistentDocument(
                &mut fresh_engine,
                &mut owner,
                &UserInteractionState::default(),
                &cs,
            );
            let left = RasterizeCurrentLayout(&engine, owner.GetDocument(), 320, 200);
            let right = RasterizeCurrentLayout(&fresh_engine, owner.GetDocument(), 320, 200);
            assert_ne!(before, left);
            if left != right {
                for (name, tree) in [("persistent", &persistent), ("fresh", &fresh)] {
                    let f = fragment(tree, id);
                    println!(
                        "{name}: size={:?} offset={:?} style={:?}",
                        f.ViewSize(),
                        f.ViewOffsetInContainer(),
                        f.Style() as *const _,
                    );
                }
                println!(
                    "pixel differences={}",
                    left.iter().zip(&right).filter(|(a, b)| a != b).count()
                );
                fn show(name: &str, tree: PaintFragmentCursor<'_>) {
                    println!(
                        "{name}: node={:?} offset={:?} size={:?}",
                        tree.PaintDataOption().map(|data| (data.ViewNodeId(), data.ViewKind())),
                        tree.ViewOffsetInContainer(),
                        tree.ViewSize()
                    );
                    for child in tree.Children() {
                        show(name, child);
                    }
                }
                show("persistent", PaintFragmentCursor::FromHandle(&persistent));
                show("fresh", PaintFragmentCursor::FromHandle(&fresh));
            }
            assert!(left == right, "reused layout must export current colors");
        });
    }
    #[test]
    fn inline_background_presence_changes_match_fresh_pixels() {
        crate::test_thread::run(|| {
            use dom::persistent_document::DOMAttribute;

            let mut engine = LayoutEngine::new(&crate::CreateLayoutRegistry());
            let mut owner =
                html_parser::html_parser::ParseHTML("<html><body><span id=a>hello</span></body></html>");
            resolve(&mut owner);
            let registry = crate::CreateLayoutRegistry();
            let cs = crate::CreatePageHostEnvironment(320, 200);
            LayoutPersistentDocument(
                &mut engine,
                &mut owner,
                &UserInteractionState::default(),
                &cs,
            );
            let a = dom_id(&owner, "a");
            for color in ["red", "transparent"] {
                owner.DidCommitPaint();
                owner.GetDocumentMut().SetAttribute(
                    a,
                    DOMAttribute {
                        local_name: "style".into(),
                        value: format!("background-color:{color}"),
                        ..Default::default()
                    },
                );
                resolve(&mut owner);
                // A background-color change is a paint-only StyleDifference
                // (ComputedStyle::VisualInvalidationDiff); the inline's
                // box-fragment need is Layout's own decision in
                // LayoutInline::StyleDidChange -> UpdateShouldCreateBoxFragment
                // (layout_inline.cc), checked by the pixels below.
                let impact = owner.GetDocument().Query().StyleImpact();
                assert!(impact.paint || impact.layout);
                LayoutPersistentDocument(
                    &mut engine,
                    &mut owner,
                    &UserInteractionState::default(),
                    &cs,
                );

                let mut fresh_engine = LayoutEngine::new(&registry);
                LayoutPersistentDocument(
                    &mut fresh_engine,
                    &mut owner,
                    &UserInteractionState::default(),
                    &cs,
                );
                assert!(
                    RasterizeCurrentLayout(&engine, owner.GetDocument(), 320, 200)
                        == RasterizeCurrentLayout(&fresh_engine, owner.GetDocument(), 320, 200),
                    "background presence transition must update inline fragments"
                );
            }
        });
    }
    #[test]
    fn persistent_tree_noop_reuses_objects_styles_and_cached_results() {
        crate::test_thread::run(|| {
            let mut engine = LayoutEngine::new(&crate::CreateLayoutRegistry());
            let mut owner = html_parser::html_parser::ParseHTML(
                "<html><body><div id='a' style='width:80px;height:30px'>hello</div><div id='b' style='height:40px'></div></body></html>"
            );
            resolve(&mut owner);
            let registry = crate::CreateLayoutRegistry();
            let _factories =
                layout::testing::LayoutObjectFactoryScope::new(
                    &registry.objects,
                );
            let cs = crate::CreatePageHostEnvironment(320, 200);
            ApplyFixtureEnvironment(&mut engine, owner.GetDocument(), &cs);
            let root = crate::test_thread::BuildDOMProjection(
                &mut owner,
                &UserInteractionState::default(),
                &mut engine,
            );

            {
                let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
                engine.Layout();
                engine.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint);
            }
            let a_id = owner.GetDocument().Node(dom_id(&owner, "a")).Id();
            let a = native(root, a_id);
            let result = cached(root);
            let a_result = cached(a);
            let style = unsafe { &*a }.StyleRef() as *const _;
            let heap = foundation::LayoutHeapAllocationCountForTesting();
            foundation::CollectLayoutHeapForTesting();
            // With nothing pending, Document::UpdateStyleAndLayoutTree
            // attaches nothing; request the whole-document AttachLayoutTree
            // so Layout reconciles the unchanged DOM against its tree.
            owner.InvalidateLayout();
            let root_again = crate::test_thread::BuildDOMProjection(
                &mut owner,
                &UserInteractionState::default(),
                &mut engine,
            );
            assert_eq!(root, root_again);
            assert_eq!(a, native(root_again, a_id));
            assert_eq!(style, unsafe { &*a }.StyleRef() as *const _);
            let stats = layout::testing::ResidentLayoutTree(engine.Query()).unwrap().UpdateStats().clone();
            assert!(stats.reused >= 5, "{stats:?}");
            assert_eq!((stats.created, stats.updated, stats.removed), (0, 0, 0));
            {
                let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
                engine.Layout();
                engine.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint);
            }
            assert_eq!(result, cached(root), "root must hit layout cache");
            assert_eq!(a_result, cached(a), "child must hit layout cache");
            foundation::CollectLayoutHeapForTesting();
            assert_eq!(
                heap,
                foundation::LayoutHeapAllocationCountForTesting(),
                "no-op pass must not grow the native heap"
            );
            engine.WithPaintInput(|input| {
                assert_eq!(fragment(input.Handle(), a_id).ViewSize().width, 80.0);
            }).unwrap();
        });
    }
    #[test]
    fn persistent_tree_style_text_structure_and_reattach_update_in_place() {
        crate::test_thread::run(|| {
            use dom::persistent_document::{DOMAttribute, DOMNamespace};
            let mut engine = LayoutEngine::new(&crate::CreateLayoutRegistry());
            let mut owner = html_parser::html_parser::ParseHTML(
                "<html><body><div id='a' style='width:80px;height:30px'>hello</div><div id='b' style='height:40px'></div></body></html>"
            );
            resolve(&mut owner);
            let registry = crate::CreateLayoutRegistry();
            let _factories =
                layout::testing::LayoutObjectFactoryScope::new(
                    &registry.objects,
                );
            let cs = crate::CreatePageHostEnvironment(320, 200);
            ApplyFixtureEnvironment(&mut engine, owner.GetDocument(), &cs);
            let root = crate::test_thread::BuildDOMProjection(
                &mut owner,
                &UserInteractionState::default(),
                &mut engine,
            );
            {
                let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
                engine.Layout();
                engine.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint);
            }
            let a_index = dom_id(&owner, "a");
            let b_index = dom_id(&owner, "b");
            let a_id = owner.GetDocument().Node(a_index).Id();
            let b_id = owner.GetDocument().Node(b_index).Id();
            let a = native(root, a_id);
            let b = native(root, b_id);
            let text_index = owner.GetDocument().Node(a_index).Children()[0];
            let text_id = owner.GetDocument().Node(text_index).Id();
            let text_object = native(root, text_id);
            owner.GetDocumentMut().SetAttribute(
                a_index,
                DOMAttribute {
                    local_name: "style".into(),
                    value: "width:120px;height:30px".into(),
                    ..Default::default()
                },
            );
            owner
                .GetDocumentMut()
                .SetTextContent(text_index, "updated text".into());
            resolve(&mut owner);
            let again = crate::test_thread::BuildDOMProjection(
                &mut owner,
                &UserInteractionState::default(),
                &mut engine,
            );
            assert_eq!(root, again);
            assert_eq!(a, native(again, a_id));
            assert_eq!(b, native(again, b_id));
            assert_eq!(text_object, native(again, text_id));
            {
                let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
                engine.Layout();
                engine.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint);
            }
            engine.WithPaintInput(|input| {
                assert_eq!(fragment(input.Handle(), a_id).ViewSize().width, 120.0);
            }).unwrap();
            assert_eq!(
                unsafe { &*text_object }
                    .DOMNodeHandle()
                    .and_then(|node| node.Get(owner.GetDocument()))
                    .expect("text object keeps its DOM Text node")
                    .data(),
                "updated text"
            );
            let body = owner.GetDocument().Node(a_index).Parent().unwrap();
            let c = owner
                .GetDocumentMut()
                .CreateElementDefault(DOMNamespace::kHTML, "div".into());
            let c_id = owner.GetDocument().Node(c).Id();
            owner.GetDocumentMut().InsertBefore(body, c, a_index);
            owner.GetDocumentMut().InsertBefore(body, b_index, c);
            resolve(&mut owner);
            let again = crate::test_thread::BuildDOMProjection(
                &mut owner,
                &UserInteractionState::default(),
                &mut engine,
            );
            assert_eq!(root, again);
            assert_eq!(a, native(again, a_id));
            // Moving b is Node::RemoveChild then InsertBefore: removal runs
            // Node::DetachLayoutTree (container_node.cc), and the insertion
            // attaches a new LayoutObject, so only the untouched a keeps
            // its object; b's new object is the one retained from here.
            let b = native(again, b_id);
            assert!(!b.is_null());
            {
                let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
                engine.Layout();
                engine.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint);
            }
            engine.WithPaintInput(|input| {
                assert!(fragment(input.Handle(), b_id).ViewOffsetInContainer().y < fragment(input.Handle(), a_id).ViewOffsetInContainer().y);
            }).unwrap();
            let removed = foundation::WeakPersistent::from_ptr(native(again, c_id));
            owner.GetDocumentMut().Remove(c);
            owner.GetDocumentMut().SetAttribute(
                a_index,
                DOMAttribute {
                    local_name: "style".into(),
                    value: "display:flex;width:120px;height:30px".into(),
                    ..Default::default()
                },
            );
            resolve(&mut owner);
            let again = crate::test_thread::BuildDOMProjection(
                &mut owner,
                &UserInteractionState::default(),
                &mut engine,
            );
            assert_eq!(root, again);
            assert_eq!(b, native(again, b_id));
            assert!(unsafe { &*native(again, a_id) }.IsFlexibleBox());
            assert!(native(again, c_id).is_null());
            {
                let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
                engine.Layout();
                engine.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint);
            }
            foundation::CollectLayoutHeapForTesting();
            assert!(
                removed.Get().is_null(),
                "detached object must be collectible while the engine remains alive"
            );
            engine.WithPaintInput(|input| {
                assert_eq!(fragment(input.Handle(), a_id).ViewSize().width, 120.0);
            }).unwrap();
        });
    }
    #[test]
    fn persistent_mixed_inline_reorder_matches_fresh_tree_pixels() {
        crate::test_thread::run(|| {
            use dom::persistent_document::DOMAttribute;

            let mut engine = LayoutEngine::new(&crate::CreateLayoutRegistry());
            let mut owner = html_parser::html_parser::ParseHTML(
                "<html><body><div id='parent' style='width:220px'><span id='a' style='background:red'>first</span><div id='block' style='height:20px;background:green'></div><span id='b' style='background:blue'>second</span><input id='input' value='hello'></div></body></html>"
            );
            resolve(&mut owner);
            let registry = crate::CreateLayoutRegistry();
            let cs = crate::CreatePageHostEnvironment(320, 200);
            LayoutPersistentDocument(
                &mut engine,
                &mut owner,
                &UserInteractionState::default(),
                &cs,
            );
            let parent = dom_id(&owner, "parent");
            let a = dom_id(&owner, "a");
            let b = dom_id(&owner, "b");
            let input = dom_id(&owner, "input");
            owner.GetDocumentMut().InsertBefore(parent, b, a);
            owner.GetDocumentMut().SetAttribute(
                a,
                DOMAttribute {
                    local_name: "style".into(),
                    value: "font-size:24px;background:red".into(),
                    ..Default::default()
                },
            );
            owner
                .GetDocumentMut()
                .SetControlValue(input, "new value".into());
            resolve(&mut owner);
            LayoutPersistentDocument(
                &mut engine,
                &mut owner,
                &UserInteractionState::default(),
                &cs,
            );

            let mut fresh_engine = LayoutEngine::new(&registry);
            LayoutPersistentDocument(
                &mut fresh_engine,
                &mut owner,
                &UserInteractionState::default(),
                &cs,
            );
            assert_eq!(RasterizeCurrentLayout(&engine, owner.GetDocument(), 320, 200), RasterizeCurrentLayout(&fresh_engine, owner.GetDocument(), 320, 200), "anonymous inline wrappers, inherited text and form state must match a fresh rebuild");
        });
    }
    #[test]
    fn persistent_tree_recovers_after_failed_projection() {
        crate::test_thread::run(|| {
            use dom::persistent_document::DOMAttribute;
            let mut engine = LayoutEngine::new(&crate::CreateLayoutRegistry());
            let mut owner = html_parser::html_parser::ParseHTML("<html><body>hello</body></html>");
            resolve(&mut owner);
            let cs = crate::CreatePageHostEnvironment(320, 200);
            LayoutPersistentDocument(
                &mut engine,
                &mut owner,
                &UserInteractionState::default(),
                &cs,
            );
            let html = owner
                .GetDocument()
                .Node(owner.GetDocument().Root())
                .Children()
                .iter()
                .copied()
                .find(|&i| owner.GetDocument().Node(i).Type() == DOMNodeType::kElement)
                .unwrap();
            owner.GetDocumentMut().SetAttribute(
                html,
                DOMAttribute {
                    local_name: "style".into(),
                    value: "display:none".into(),
                    ..Default::default()
                },
            );
            resolve(&mut owner);
            // A document element that generates no box keeps the Document's
            // LayoutView (Document::Initialize creates it over the Document,
            // document.cc:3298-3306): the projection lays out an empty view
            // instead of failing.
            let hidden = LayoutPersistentDocument(
                &mut engine,
                &mut owner,
                &UserInteractionState::default(),
                &cs,
            );
            assert_eq!(PaintFragmentCursor::FromHandle(&hidden).ViewSize().width, 320.0);
            drop(hidden);
            owner.GetDocumentMut().RemoveAttribute(html, "style", "");
            resolve(&mut owner);
            let recovered = LayoutPersistentDocument(
                &mut engine,
                &mut owner,
                &UserInteractionState::default(),
                &cs,
            );
            assert_eq!(PaintFragmentCursor::FromHandle(&recovered).ViewSize().width, 320.0);
        });
    }
    #[test]
    fn line_clamp_relayout_finishes_for_nested_video_titles() {
        crate::test_thread::run(|| {
            let mut engine = LayoutEngine::new(&crate::CreateLayoutRegistry());
            let mut owner = html_parser::html_parser::ParseHTML(
                "<html><body><section style='display:grid;grid-template-columns:100px 100px'>\
                 <article><h3 id='title' style='display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:2;overflow:hidden;font-size:14px;line-height:20px;margin:0'>\
                 这是一个很长的视频标题需要正确换行并且在两行之后显示省略号这是更多文字\
                 </h3></article><article>next card</article></section></body></html>"
            );
            let id = (0..owner.GetDocument().NodeCount())
                .find(|&i| {
                    owner
                        .GetDocument()
                        .Node(i)
                        .FindAttribute("id")
                        .is_some_and(|a| a.value == "title")
                })
                .map(|i| owner.GetDocument().Node(i).Id())
                .unwrap();
            resolve(&mut owner);
            let root = LayoutPersistentDocument(
                &mut engine,
                &mut owner,
                &UserInteractionState::default(),
                &crate::CreatePageHostEnvironment(320, 200),
            );
            fn find(f: PaintFragmentCursor<'_>, id: u64) -> Option<PaintFragmentCursor<'_>> {
                if f.PaintDataOption().is_some_and(|data| {
                    data.ViewNodeId() == id
                        && data.ViewKind() == layout::result::FragmentKind::kBox
                }) {
                    return Some(f);
                }
                f.Children().find_map(|c| find(c, id))
            }
            let title = find(PaintFragmentCursor::FromHandle(&root), id).expect("title fragment");
            let height = title.ViewSize().height;
            assert!(height > 0.0 && height <= 40.0, "title height {height}");
        });
    }
}

#[cfg(test)]
mod heap_lifecycle_tests {
    use super::*;
    #[test]
    fn unchanged_layout_does_not_collect_other_pages_but_new_objects_still_collect() {
        crate::test_thread::run(|| {
            use std::{cell::Cell, rc::Rc};
            struct Sentinel(Rc<Cell<usize>>);
            impl foundation::Traceable for Sentinel {
                fn Trace(&self, _: &mut foundation::Visitor<'_>) {
                    self.0.set(self.0.get() + 1);
                }
            }
            let traces = Rc::new(Cell::new(0));
            let anchor;
            {
                let _scope = foundation::LayoutHeapScope::new();
                anchor = foundation::Persistent::from_ptr(foundation::MakeGarbageCollected(
                    Sentinel(traces.clone()),
                ));
            }
            let mut engine = LayoutEngine::new(&crate::CreateLayoutRegistry());
            let mut owner =
                html_parser::html_parser::ParseHTML("<html><body><input value=address></body></html>");
            let cs = crate::CreatePageHostEnvironment(320, 200);
            crate::page::lifecycle::test_support::ResolveLayoutStyles(&mut owner, &cs);
            let interaction = UserInteractionState::default();
            LayoutPersistentDocument(&mut engine, &mut owner, &interaction, &cs);
            let before = traces.get();
            let count = foundation::LayoutHeapAllocationCountForTesting();
            for _ in 0..3 {
                LayoutPersistentDocument(&mut engine, &mut owner, &interaction, &cs);
            }
            assert_eq!(
                traces.get(),
                before,
                "unchanged lifecycle must not trace unrelated resident Page objects"
            );
            assert_eq!(foundation::LayoutHeapAllocationCountForTesting(), count);
            let mut second_engine = LayoutEngine::new(&crate::CreateLayoutRegistry());
            let mut second = html_parser::html_parser::ParseHTML("<html><body>another Page</body></html>");
            crate::page::lifecycle::test_support::ResolveLayoutStyles(&mut second, &cs);
            LayoutPersistentDocument(&mut second_engine, &mut second, &interaction, &cs);
            assert!(
                foundation::LayoutHeapAllocationCountForTesting() > count,
                "the second Page's lifecycle allocates new objects"
            );
            // The lifecycle defers collection (LayoutHeapScope::
            // DeferCollection, as frame_step's does); the owner's
            // low-priority turn collects the new allocations
            // (the document thread's CollectLayoutHeapIncrementally).
            foundation::CollectLayoutHeapForTesting();
            assert!(
                traces.get() > before,
                "new allocations still require collection by the owner turn"
            );
            std::hint::black_box(anchor);
        });
    }
}

mod style_tests {
    // The Page composes its media values with document_resources' source
    // selection (page/opening.rs); these wrappers compose them the same way.
    fn SelectResponsiveImage(
        document: &dom::Document,
        index: usize,
        constraints: &PageHostEnvironment,
        scheme: style::PreferredColorScheme,
        forced: style::media_queries::forced_colors::ForcedColors,
        is_loaded: &dyn Fn(&str) -> bool,
    ) -> Option<dom::persistent_document::ResponsiveImageSelection> {
        let media = super::MediaValuesForLayout(constraints, scheme, forced);
        document_resources::responsive_image::SelectResponsiveImage(
            document,
            index,
            &style::media_queries::MediaValuesCached::new(&media),
            is_loaded,
            image_decoders::skia_image_decoder::BITMAP_TYPES,
        )
    }
    fn SelectResponsiveImageFromAttributes(
        input: &document_resources::ResponsiveImageInput,
        constraints: &PageHostEnvironment,
        scheme: style::PreferredColorScheme,
        forced: style::media_queries::forced_colors::ForcedColors,
        is_loaded: &dyn Fn(&str) -> bool,
    ) -> Option<dom::persistent_document::ResponsiveImageSelection> {
        let media = super::MediaValuesForLayout(constraints, scheme, forced);
        document_resources::responsive_image::SelectResponsiveImageFromAttributes(
            input,
            &style::media_queries::MediaValuesCached::new(&media),
            is_loaded,
            image_decoders::skia_image_decoder::BITMAP_TYPES,
        )
    }
    use super::*;
    use crate::dom_mutation::ApplyDOMTreeMutation;
    use javascript::{
        javascript_runtime::JavaScriptRuntime, quickjs_javascript_runtime::QuickJsJavaScriptRuntime,
    };
    use webapi::dom_bindings::DOMJavaScriptBindings;

    #[test]
    fn desktop_media_values_expose_fine_pointer_and_hover() {
        let constraints = BareFixtureHost(1280.0, 800.0);
        let values = MediaValuesForLayout(
            &constraints,
            style::PreferredColorScheme::kLight,
            style::media_queries::forced_colors::ForcedColors::kNone,
        );
        assert_eq!(values.primary_pointer_type, PointerType::kPointerFineType);
        assert_eq!(
            values.available_pointer_types,
            PointerType::kPointerFineType as i32
        );
        assert_eq!(values.primary_hover_type, HoverType::kHoverHoverType);
        assert_eq!(
            values.available_hover_types,
            HoverType::kHoverHoverType as i32
        );
    }

    #[test]
    fn responsive_picture_uses_css_media_sizes_and_effective_dpr() {
        let owner = html_parser::html_parser::ParseHTML(
            "<picture><source media='(min-width:600px)' sizes='50vw' \
             srcset='bad.png 1.x, wide-1.png 400w, wide-2.png 800w'>\
             <img src='fallback.png' sizes='100vw' \
             srcset='narrow-1.png 400w, narrow-2.png 800w'></picture>",
        );
        let document = owner.GetDocument();
        let image = (0..document.NodeCount())
            .find(|&node| document.Node(node).IsHTMLElement("img"))
            .unwrap();
        let mut constraints = BareFixtureHost(800.0, 600.0);
        // A screen scale of 1 under layout zoom 2: the environment stores
        // LocalFrame::DevicePixelRatio, their product (frame_environment.rs).
        constraints.environment.device_pixel_ratio = 2.0;
        constraints.environment.layout_zoom_factor = 2.0;
        assert_eq!(
            SelectResponsiveImage(
                document,
                image,
                &constraints,
                style::PreferredColorScheme::kLight,
                style::media_queries::forced_colors::ForcedColors::kNone,
                &|_| false,
            )
            .unwrap()
            .source,
            "wide-2.png"
        );
    }

    #[test]
    fn preload_picture_selection_matches_dom_and_loaded_candidate_policy() {
        let owner = html_parser::html_parser::ParseHTML(
            "<picture><source type='image/unsupported' srcset='unsupported.png 2x'>\
             <source media='(max-width:600px)' srcset='small.png 2x'>\
             <source type='image/png; codecs=example' sizes='50vw' \
             srcset='one.png 400w, two.png 800w, cached.png 1600w'>\
             <img src='fallback.png' srcset='fallback-2.png 2x'>\
             <source srcset='after-image.png 4x'></picture>",
        );
        let document = owner.GetDocument();
        let image = (0..document.NodeCount())
            .find(|&node| document.Node(node).IsHTMLElement("img"))
            .unwrap();
        let input = document_resources::ResponsiveImageInput {
            src: Some("fallback.png".into()),
            srcset: Some("fallback-2.png 2x".into()),
            picture_sources: vec![
                document_resources::ResponsiveImageSourceInput {
                    image_type: Some("image/unsupported".into()),
                    srcset: Some("unsupported.png 2x".into()),
                    ..Default::default()
                },
                document_resources::ResponsiveImageSourceInput {
                    media: Some("(max-width:600px)".into()),
                    srcset: Some("small.png 2x".into()),
                    ..Default::default()
                },
                document_resources::ResponsiveImageSourceInput {
                    image_type: Some("image/png; codecs=example".into()),
                    sizes: Some("50vw".into()),
                    srcset: Some("one.png 400w, two.png 800w, cached.png 1600w".into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut constraints = BareFixtureHost(800.0, 600.0);
        // A screen scale of 1 under layout zoom 2: the environment stores
        // LocalFrame::DevicePixelRatio, their product (frame_environment.rs).
        constraints.environment.device_pixel_ratio = 2.0;
        constraints.environment.layout_zoom_factor = 2.0;
        for (loaded, expected_source, expected_density) in
            [(false, "two.png", 2.0), (true, "cached.png", 4.0)]
        {
            let cache = |source: &str| loaded && source == "cached.png";
            let speculative = SelectResponsiveImageFromAttributes(
                &input,
                &constraints,
                style::PreferredColorScheme::kLight,
                style::media_queries::forced_colors::ForcedColors::kNone,
                &cache,
            )
            .unwrap();
            let authoritative = SelectResponsiveImage(
                document,
                image,
                &constraints,
                style::PreferredColorScheme::kLight,
                style::media_queries::forced_colors::ForcedColors::kNone,
                &cache,
            )
            .unwrap();
            assert_eq!(speculative.source, expected_source);
            assert_eq!(speculative.density, Some(expected_density));
            assert_eq!(authoritative.source, speculative.source);
            assert_eq!(authoritative.density, speculative.density);
        }
    }

    #[test]
    fn javascript_computed_style_reads_real_cascade_and_live_mutations() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
            "<html><body><style>.old{font-size:20px;padding-left:3px}.new{font-size:30px;padding-left:7px}input:placeholder-shown{font-weight:600}input:not(:placeholder-shown){font-weight:800}</style><div id=box class=old></div><input id=search placeholder=search></body></html>",
        )));
        let sheet = style::ParseCSS(
            std::rc::Rc::new(weborigin::URLProvider),
            ".old{font-size:20px;padding-left:3px}.new{font-size:30px;padding-left:7px}input:placeholder-shown{font-weight:600}input:not(:placeholder-shown){font-weight:800}",
        );
        document
            .borrow_mut()
            .GetDocumentMut()
            .AppendStyleSheet(sheet);
        let environment = MediaValuesCachedData {
            viewport_width: 1024.0,
            viewport_height: 768.0,
            small_viewport_width: 1024.0,
            small_viewport_height: 768.0,
            large_viewport_width: 1024.0,
            large_viewport_height: 768.0,
            dynamic_viewport_width: 1024.0,
            dynamic_viewport_height: 768.0,
            device_width: 1024,
            device_height: 768,
            em_size: 16.0,
            media_type: foundation::String::from("screen"),
            scripting: style::media_queries::scripting::Scripting::kEnabled,
            ..Default::default()
        };
        let host = CreateStyleBindingsHost(document.clone(), environment);
        let mutated = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::WithHost(
            document,
            Box::new(move |mutation| ApplyDOMTreeMutation(&mut mutated.borrow_mut(), mutation)),
            host,
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings);
        assert!(runtime
            .Evaluate(&realm, webapi::DOMBootstrapSource(), "dom-webidl")
            .Succeeded());
        let result=runtime.Evaluate(&realm,r#"
            function check(v,m){if(!v)throw Error(m)}
            var box=document.getElementById('box'), input=document.getElementById('search');
            var style=getComputedStyle(box);
            check(style.fontSize==='20px','resolved font');check(style.paddingLeft==='3px','resolved padding');
            box.className='new';check(style.fontSize==='30px','live class');check(style.paddingLeft==='7px','live padding');
            check(getComputedStyle(input).fontWeight==='600','placeholder selector');input.value='typed';check(getComputedStyle(input).fontWeight==='800','current control state');
            box.style.fontSize='40px';check(style.fontSize==='40px','inline style mutation');
        "#,"live-styles");
        assert!(result.Succeeded(), "{:?}", result.exception);
    }
}

#[cfg(test)]
mod measurement_tests {
    use super::*;
    use crate::dom_mutation::ApplyDOMTreeMutation;
    use javascript::{
        javascript_runtime::JavaScriptRuntime, quickjs_javascript_runtime::QuickJsJavaScriptRuntime,
    };
    use webapi::dom_bindings::DOMJavaScriptBindings;
    // The C++ reference fixtures live in the untracked
    // `artifacts/cpp-reference/` directory; they are read at run time so the
    // crate compiles without them.
    fn CppReference(name: &str) -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../artifacts/cpp-reference")
            .join(name);
        std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("missing C++ reference {}: {error}", path.display()))
    }
    #[test]
    #[ignore = "TODO(test-repair): needs the untracked artifacts/cpp-reference/persistent-measurement* fixtures"]
    fn live_javascript_metrics_and_client_rects_match_cpp_after_mutations() {
        crate::test_thread::run(live_measurement_body);
    }
    fn live_measurement_body() {
        let results = CppReference("persistent-measurement-results.tsv");
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(&CppReference(
            "persistent-measurement.html",
        ))));
        document
            .borrow_mut()
            .GetDocumentMut()
            .AppendStyleSheet(style::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), &CppReference("persistent-measurement.css")));
        assert_eq!(
            results.lines().count(),
            36,
            "frozen C++ evidence must contain all 12 nodes in all 3 stages"
        );
        let mut space = BareFixtureHost(1024.0, 768.0);
        space
            .fonts
            .push(layout::values::FontFace {
                family: "sans-serif".into(),
                bytes: include_bytes!("../../../../../../assets/fonts/Roboto-Regular.ttf")
                    .as_slice()
                    .into(),
                ..Default::default()
            });
        space.viewport = Some(
            layout::values::ViewportGeometry {
                size: layout::values::IntSize {
                    width: 1024,
                    height: 768,
                },
                overscroll_type:
                    layout::values::OverscrollType::kTransform,
                ..Default::default()
            },
        );
        space.environment.scrollbar_theme = Some(
            layout::values::ScrollbarThemeMetrics {
                auto_thickness: 15,
                thin_thickness: 7,
                minimum_thumb_length: 24,
                has_buttons: true,
                uses_overlay_scrollbars: true,
                ..Default::default()
            },
        );
        let constraints = Rc::new(RefCell::new(space));
        let host = CreateLayoutBindingsHost(
            document.clone(),
            constraints,
            Rc::new(RefCell::new(UserInteractionState::default())),
        );
        let mutated = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::WithHost(
            document,
            Box::new(move |mutation| ApplyDOMTreeMutation(&mut mutated.borrow_mut(), mutation)),
            host,
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings);
        assert!(runtime
            .Evaluate(&realm, webapi::DOMBootstrapSource(), "dom-webidl")
            .Succeeded());
        for stage in 0..3 {
            let mutate = match stage {
                1 => "document.getElementById('box').className='wide'",
                2 => {
                    "document.getElementById('box').style.cssText='width:55.5px;height:40.75px';document.getElementById('box').appendChild(document.getElementById('move'))"
                }
                _ => "",
            };
            let result = runtime.Evaluate(&realm, mutate, "measurement-mutation");
            assert!(result.Succeeded(), "{:?}", result.exception);
            for line in results.lines() {
                let (key, rest) = line.split_once('\t').unwrap();
                let (s, id) = key.split_once(':').unwrap();
                if s.parse::<usize>().unwrap() != stage {
                    continue;
                }
                let expected = rest
                    .split('\t')
                    .map(|v| v.parse::<f64>().unwrap())
                    .collect::<Vec<_>>();
                let values = expected
                    .iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                let script = format!(
                    r#"(function() {{
                    const node=document.getElementById('{id}'), style=getComputedStyle(node);
                    const actual=[node.offsetWidth,node.offsetHeight,node.clientWidth,node.clientHeight,parseFloat(style.width),parseFloat(style.height),node.clientLeft,node.clientTop,node.scrollWidth,node.scrollHeight];
                    const rects=node.getClientRects(); actual.push(rects.length);for(const r of rects)actual.push(r.x,r.y,r.width,r.height);
                    const expected=[{values}];if(actual.length!==expected.length)throw Error('rect count '+actual+' != '+expected);
                    for(let i=0;i<actual.length;i++)if(actual[i]!==expected[i])throw Error('stage {stage} id {id} field '+i+' '+actual[i]+' != '+expected[i]);
                    const bounds=node.getBoundingClientRect();if(rects.length===1&&(bounds.x!==rects[0].x||bounds.y!==rects[0].y||bounds.width!==rects[0].width||bounds.height!==rects[0].height))throw Error('bounding rect');
                }})()"#
                );
                let result = runtime.Evaluate(&realm, &script, "cpp-native-measurement");
                assert!(result.Succeeded(), "{:?}", result.exception);
            }
        }
    }
}

#[cfg(test)]
mod font_tests {
    use font_engine::{
        description::FontFace,
        mutation::{FontContextVersion, FontMutation},
        system::{
            FontQueryCollector, SystemFontAnswer, SystemFontFace, SystemFontFaceId,
            SystemFontProvider, SystemFontQuery, SystemFontRequest,
        },
        FontEngine,
    };
    use std::{cell::RefCell, rc::Rc};
    struct Provider {
        calls: Rc<RefCell<Vec<SystemFontQuery>>>,
    }
    impl SystemFontProvider for Provider {
        fn Resolve(&mut self, request: &SystemFontRequest) -> SystemFontAnswer {
            self.calls.borrow_mut().push(request.query.clone());
            match &request.query {
                SystemFontQuery::MatchFamily { family, .. } if family == "RequestedFont" => {
                    SystemFontAnswer::Faces(vec![SystemFontFace {
                        id: SystemFontFaceId("test-exact".into()),
                        face: FontFace {
                            family: family.clone(),
                            ..Default::default()
                        },
                    }])
                }
                SystemFontQuery::OpenFace { .. } => SystemFontAnswer::Face(FontFace {
                    family: "Real Native Name".into(),
                    bytes: include_bytes!("../../../../../../assets/fonts/Roboto-Regular.ttf")
                        .as_slice()
                        .into(),
                    ..Default::default()
                }),
                _ => SystemFontAnswer::Unavailable,
            }
        }
    }
    /// FontEngine::CompleteSystemQueries, as the lifecycle's font step
    /// calls it: discovery then the exact open, known answers without I/O,
    /// and a cached terminal negative answer.
    #[test]
    fn query_completion_preserves_alias_and_negative_answers_terminate() {
        crate::test_thread::run(|| {
            let calls = Rc::new(RefCell::new(vec![]));
            let mut provider = Provider {
                calls: calls.clone(),
            };
            let collector = FontQueryCollector::default();
            let mut engine = FontEngine::new(FontContextVersion::default(), Default::default());
            engine
                .Apply(FontMutation::BindQueryCollector(Some(collector.clone())))
                .expect("query collector binding");
            let query = SystemFontQuery::MatchFamily {
                family: "RequestedFont".into(),
                weight: 400.,
                italic: false,
                locale: "en".into(),
            };
            collector.Push(query.clone());
            assert!(engine.CompleteSystemQueries(&mut provider).unwrap().changed);
            assert_eq!(calls.borrow().len(), 2, "metadata then exact byte open");
            let faces = engine.ResolvedFaces();
            assert_eq!(faces[0].family, "RequestedFont");
            assert!(!faces[0].bytes.is_empty());
            collector.Push(query);
            assert!(!engine.CompleteSystemQueries(&mut provider).unwrap().changed);
            assert_eq!(calls.borrow().len(), 2, "known answers do not perform I/O");
            let missing = SystemFontQuery::MatchUniqueName {
                name: "no such face".into(),
            };
            collector.Push(missing.clone());
            assert!(!engine.CompleteSystemQueries(&mut provider).unwrap().changed);
            collector.Push(missing);
            assert!(!engine.CompleteSystemQueries(&mut provider).unwrap().changed);
            assert_eq!(calls.borrow().len(), 3, "negative reply is terminal and cached");
        });
    }
}
