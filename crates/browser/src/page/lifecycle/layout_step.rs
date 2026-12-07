#![allow(non_snake_case)]
use dom::{DOMLayoutMutations, UserInteractionState, DOM};
use layout::result::LayoutResultHandle;
use layout::lifecycle::{PrePaintInputUpdate, Until};
use layout::{LayoutEngine, values::ConstraintSpace};
/// Document::UpdateStyleAndLayoutTree's attachment stage. The document emits
/// its existing incremental mutations into the same resident LayoutObject tree;
/// this stage does not calculate or publish fragment geometry.
pub(crate) fn SynchronizeLayoutTreeWithEngine(
    engine: &mut LayoutEngine,
    owner: &mut DOM,
    interaction: &UserInteractionState,
    constraints: &ConstraintSpace,
) {
    let _trace = browser_tracing::span("layout", "Page.SynchronizeLayoutTree");
    // Attachment is part of the synchronous style/layout lifecycle, including
    // forced layout from script. Its per-node LayoutHeapScopes must not run a
    // stop-the-world collection at each exit: allocation pressure requests
    // collection and the owner services it from a low-priority turn, matching
    // cppgc's scheduled-GC boundary (see LayoutDocumentWithEngineAtStage).
    let mut heap_scope = foundation::LayoutHeapScope::new();
    heap_scope.DeferCollection();
    owner.EmitConstraints(constraints, |document, mutation| {
        engine.Apply(document, mutation);
    });
    owner.EmitLayoutMutations(interaction, |document, mutation| !engine.Apply(document, mutation).is_empty());
    RecordLayoutDetachEffects(engine, owner);
}
fn RecordLayoutDetachEffects(engine: &mut LayoutEngine, owner: &DOM) {
    let queue = owner.GetDocument().AttributeLifecycle();
    for id in engine.TakeDetachedElements() {
        queue.RecordElementLayoutDetached(id);
    }
}
/// Document::Shutdown uses the same native destruction and identity effects
/// as an ordinary tree-sync detach, before StyleEngine::DidDetach.
pub(crate) fn DetachDocumentLayoutTreeWithEngine(engine: &mut LayoutEngine, owner: &DOM) {
    owner.DetachLayoutTree(|document, mutation| {
        engine.Apply(document, mutation);
    });
    RecordLayoutDetachEffects(engine, owner);
}

// cpp: browser/browser.cc:1733-1743
pub fn LayoutPersistentDocument(
    engine: &mut LayoutEngine,
    owner: &mut DOM,
    interaction: &UserInteractionState,
    constraints: &ConstraintSpace,
) -> LayoutResultHandle {
    LayoutDocumentWithEngine(engine, owner, interaction, constraints);
    // A second owner of the same resident result for the embedder API; the
    // engine keeps it published.
    engine
        .GetLayoutResult()
        .expect("successful layout has fragments")
        .Handle()
        .clone()
}

/// Synchronize the document's resident tree, then update the retained engine's
/// current native layout result through its single layout publication entry point.
pub(crate) fn LayoutDocumentWithEngine(
    engine: &mut LayoutEngine,
    owner: &mut DOM,
    interaction: &UserInteractionState,
    constraints: &ConstraintSpace,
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
    constraints: &ConstraintSpace,
    purpose: layout::lifecycle::LayoutUpdateKind,
) -> bool {
    let _trace = browser_tracing::span("layout", "Page.LayoutDocumentWithEngine");
    // Tree synchronization, layout and export form one synchronous lifecycle.
    // Their nested scopes must not collect every resident Page on this thread.
    // Allocation pressure requests collection; the host services it from a
    // low-priority owner turn, matching cppgc's scheduled-GC boundary.
    let profile = browser_tracing::profile_input()
        .then(std::time::Instant::now);
    let mut heap_scope = foundation::LayoutHeapScope::new();
    SynchronizeLayoutTreeWithEngine(engine, owner, interaction, constraints);
    let build_done = profile.map(|start| start.elapsed());
    let updated = match purpose {
        layout::lifecycle::LayoutUpdateKind::Paint => {
            engine.Update(owner.GetDocument(), layout::lifecycle::Until::PrePaint).updated
        }
        layout::lifecycle::LayoutUpdateKind::Layout => {
            engine.Update(owner.GetDocument(), layout::lifecycle::Until::LayoutClean).updated
        }
    };
    let layout_done = profile.map(|start| start.elapsed());
    heap_scope.DeferCollection();
    {
        let _trace = browser_tracing::span("layout", "LayoutHeapScopeExit");
        drop(heap_scope);
    }
    if let Some(start) = profile {
        let elapsed = start.elapsed();
        eprintln!("page-layout-phase-profile sync_ms={:.3} layout_engine_ms={:.3} heap_scope_exit_ms={:.3} total_ms={:.3}",
            build_done.unwrap().as_secs_f64() * 1000.0,
            (layout_done.unwrap() - build_done.unwrap()).as_secs_f64() * 1000.0,
            (elapsed - layout_done.unwrap()).as_secs_f64() * 1000.0,
            elapsed.as_secs_f64() * 1000.0);
    }
    updated
}

/// Run a provisional source layout for host effects such as system-font
/// misses, but do not export a fragment graph that Page could publish. The
/// native LayoutObject tree retains the result so the final certified pass can
/// reuse it after the host has completed every effect.
pub(crate) fn LayoutDocumentWithEngineWithoutPublication(
    engine: &mut LayoutEngine,
    owner: &mut DOM,
    interaction: &UserInteractionState,
    constraints: &ConstraintSpace,
) {
    let _trace = browser_tracing::span("layout", "Page.LayoutWithoutPublication");
    let mut heap_scope = foundation::LayoutHeapScope::new();
    SynchronizeLayoutTreeWithEngine(engine, owner, interaction, constraints);
    engine.Update(owner.GetDocument(), layout::lifecycle::Until::Provisional);
    heap_scope.DeferCollection();
}

/// Continue the provisional pass after Page has synchronized the native tree
/// and released the DOM borrow to run synchronous HTML attachment callbacks.
/// The callback boundary must sit between LayoutObject attachment and layout;
/// this entry point avoids repeating the incremental tree synchronization.
pub(crate) fn LayoutDocumentWithEngineWithoutPublicationAfterSynchronization(
    engine: &mut LayoutEngine,
    document: &dom::Document,
) {
    let _trace = browser_tracing::span(
        "layout",
        "Page.LayoutWithoutPublicationAfterSynchronization",
    );
    let mut heap_scope = foundation::LayoutHeapScope::new();
    engine.Update(document, layout::lifecycle::Until::Provisional);
    heap_scope.DeferCollection();
}

/// Whether query geometry is current for the pending element-state inputs.
/// This does not synchronize paint: the ordinary frame still consumes the
/// document impact. Element state a LayoutObject reads from its node
/// (Element::AttributeChanged -> LayoutObject::UpdateFromElement) invalidates
/// layout, so pending element-state or editing inputs need the ordinary
/// synchronization transaction.
pub(crate) fn MeasurementInputsMatch(
    _engine: &LayoutEngine,
    owner: &mut DOM,
    _interaction: &UserInteractionState,
) -> bool {
    let state = owner.GetDocument().StyleState();
    state.editing_input_nodes.is_empty() && state.geometry_input_nodes.is_empty()
}

/// Synchronize paint-only style inputs on the current native fragment owners
/// from the resident layout result. This is Blink's ordinary paint-only style
/// lifecycle: style and PrePaint/Paint advance, while layout geometry remains
/// the previously committed result. Returns whether the resident result is
/// current for PrePaint (`LayoutEngine::GetLayoutResult`); false means the
/// caller must run layout.
pub(crate) fn PublishPaintDataWithEngine(
    engine: &mut LayoutEngine,
    owner: &mut DOM,
    interaction: &UserInteractionState,
) -> bool {
    let mut trace = browser_tracing::span("layout", "Page.PublishPaintDataWithEngine");
    let mut heap_scope = foundation::LayoutHeapScope::new();
    heap_scope.DeferCollection();
    let state = owner.GetDocument().StyleState();
    let mut nodes = Vec::new();
    let mut area_images = Vec::new();
    // ImagePainter reads the focused HTMLAreaElement through its LayoutImage.
    // A style/focus change on the display:none area therefore notifies the
    // associated image's LayoutImage (LayoutImage::AreaElementFocusChanged),
    // not an invented area box.
    for id in state.paint_style_nodes.iter().copied() {
        if let Some(image) = owner.GetDocument().ImageMapImageForAreaId(id) {
            if owner.GetDocument().ImageMapAreaHasPotentialPath(id) && !area_images.contains(&image)
            {
                area_images.push(image);
            }
            continue;
        }
        if !nodes.contains(&id) {
            nodes.push(id);
        }
    }
    trace.set(
        "requires_export",
        state.paint_style_requires_export as u8 as f64,
    );
    trace.set("input_nodes", nodes.len() as f64);
    // Pending SVG resource invalidations (Document::
    // InvalidatePendingSVGResources) are delivered by EmitLayoutMutations.
    let targeted = !state.paint_style_requires_export
        && !owner.GetDocument().HasPendingSVGResourceInvalidations()
        && area_images.is_empty()
        && !nodes.is_empty()
        && nodes.iter().all(|&id| {
            owner.EmitPaintInputs(id, interaction, |document, mutation| !engine.Apply(document, mutation).is_empty())
        })
        && engine.Update(owner.GetDocument(), Until::PaintInputs(PrePaintInputUpdate::PendingNodes)).updated;
    if targeted {
        return true;
    }
    for image in area_images {
        owner.EmitGeometryInput(image, interaction, |document, mutation| {
            !engine.Apply(document, mutation).is_empty()
        });
    }
    owner.EmitLayoutMutations(interaction, |document, mutation| !engine.Apply(document, mutation).is_empty());
    RecordLayoutDetachEffects(engine, owner);
    if !engine.Update(owner.GetDocument(), Until::PaintInputs(PrePaintInputUpdate::Document)).updated {
        return false;
    }
    heap_scope.DeferCollection();
    true
}

/// Direct animation update for compositor-friendly paint properties. The Page
/// supplies only nodes sampled in the current animation batch; any missing or
/// geometry-dirty native object rejects the whole fast path. Returns whether
/// the resident result is current for PrePaint.
pub(crate) fn RefreshTargetedPaintDataWithEngine(
    engine: &mut LayoutEngine,
    owner: &DOM,
    nodes: &[u64],
) -> bool {
    let _trace = browser_tracing::span("layout", "Page.RefreshTargetedPaintDataWithEngine");
    if nodes.is_empty() {
        return false;
    }
    for &node_id in nodes {
        let mut applied = false;
        if !owner.EmitPaintStyle(node_id, |document, mutation| {
            applied = !engine.Apply(document, mutation).is_empty();
        }) || !applied
        {
            return false;
        }
    }
    engine
        .Update(owner.GetDocument(), Until::PaintInputs(PrePaintInputUpdate::AnimatedNodes))
        .updated
}

/// A proven offset-only change retains the completed frame's geometry. Mixed
/// mutations still enter LayoutEngine::Update and verify result identity before
/// refreshing paint-only scroll, sticky and scrollbar properties.
pub(crate) use layout::lifecycle::ScrollLayoutUpdate;

pub(crate) use layout::lifecycle::{ScrollLayoutFallback, ScrollLayoutResult};

#[cfg(test)]
pub(crate) fn LayoutPersistentScrollDocument(
    engine: &mut LayoutEngine,
    owner: &mut DOM,
    constraints: &ConstraintSpace,
    scrollers: &[u64],
    scroll_only: bool,
) -> bool {
    LayoutPersistentScrollDocumentWithMode(
        engine,
        owner,
        constraints,
        scrollers,
        scroll_only,
    )
    .update
    .is_some()
}

/// The scroll lifecycle for `scrollers`, whose resident
/// PaintLayerScrollableAreas already took their offsets
/// (ScrollableArea::SetScrollOffset / DidCompositorScroll ->
/// PaintLayerScrollableArea::UpdateScrollOffset, core/paint/
/// paint_layer_scrollable_area.cc:427-453 at Chromium
/// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). Nothing replays an offset:
/// the areas carry SetNeedsPaintPropertyUpdate, and Layout refreshes their
/// paint properties on the resident result.
pub(crate) fn LayoutPersistentScrollDocumentWithMode(
    engine: &mut LayoutEngine,
    owner: &mut DOM,
    constraints: &ConstraintSpace,
    scrollers: &[u64],
    scroll_only: bool,
) -> ScrollLayoutResult {
    // Read the resident result (LayoutView::GetPhysicalFragment) only for
    // the admission below; the scroll update then runs on the same owner.
    let admission = {
        // Scroll-investigation trace: the cost of this cull admission. The
        // lookups are per scroller, so no fragment is walked.
        let mut admission_trace = browser_tracing::span("layout", "Page.CullRectAdmission");
        let admission_start = admission_trace.is_recording().then(std::time::Instant::now);
        let _document_lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
        let admission = engine.GetLayoutResult().map(|result| {
            // Source: core/paint/cull_rect_updater.cc and
            // platform/graphics/paint/cull_rect.cc (HasScrolledEnough).
            // Chromium keeps the old expanded cull rect until the scroll delta
            // reaches the changed-enough distance, then CullRectUpdater
            // refreshes it and forces repaint if the painted extent changes.
            // Rechrom culls while projecting native fragments, so request a
            // fresh projection from the unchanged LayoutResult at the same
            // boundary. CullRectUpdater runs during each PrePaint lifecycle;
            // a wheel phase does not defer that decision until the gesture
            // ends. Each scroller is reached in O(1) through its own
            // PaintLayerScrollableArea's box (PaintLayerScrollableArea::
            // FromNode), and the current offset is the area's own.
            let refresh_cull_rect = scrollers.iter().any(|&id| {
                let (Some(scroller), Some(offset)) =
                    (result.ScrollerPaintCursor(id), engine.Scroll().ScrollOffset(id))
                else {
                    return false;
                };
                paint::testing::CullRectUpdater::HasScrolledEnough(
                    &scroller,
                    scroller.DocumentResources().map(|resources| &**resources),
                    offset,
                )
            });
            let all_resident = scrollers.iter().all(|&id| result.HasLayoutObjectForNode(id));
            (refresh_cull_rect, all_resident)
        });
        if let Some(start) = admission_start {
            admission_trace.set("scrollers", scrollers.len() as f64);
            admission_trace.set("fragments_walked", 0.0);
            if let Some((refresh_cull_rect, all_resident)) = admission {
                admission_trace.set("changed_enough", refresh_cull_rect as u8 as f64);
                admission_trace.set("all_resident", all_resident as u8 as f64);
            }
            admission_trace.set("elapsed_us", start.elapsed().as_secs_f64() * 1e6);
        }
        admission
    };
    let Some((refresh_cull_rect, all_resident)) = admission else {
        return ScrollLayoutResult::Refused(ScrollLayoutFallback::NoResidentResult);
    };
    let style_impact = owner.GetDocument().StyleState().impact;
    if style_impact.layout || style_impact.reattach {
        return ScrollLayoutResult::Refused(ScrollLayoutFallback::LayoutStyleImpact);
    }
    if !all_resident {
        return ScrollLayoutResult::Refused(ScrollLayoutFallback::ScrollerNotResident);
    }
    // Chromium's CullRectUpdater may rebuild paint properties while scrolling,
    // but cppgc does not synchronously collect when that API call returns.
    // Keep this frame-aligned path inside the Page's scheduled-GC boundary;
    // allocation pressure is serviced by the document queue after input goes
    // quiet instead of pausing the gesture at each cull-rect refresh.
    let mut heap_scope = foundation::LayoutHeapScope::new();
    heap_scope.DeferCollection();
    if !scroll_only {
        owner.EmitConstraints(constraints, |document, mutation| {
            engine.Apply(document, mutation);
        });
    }
    engine
        .Update(owner.GetDocument(), Until::Scroll {
            offset_only: scroll_only,
            refresh_cull_rect,
        })
        .scroll
        .expect("Until::Scroll reports its scroll outcome")
}

#[cfg(test)]
pub(crate) mod test_support {
    //! Test-only readers over a LayoutEngine's resident result, through the
    //! same doors the Page uses (boundary 4: `GetLayoutResult` borrowed by
    //! `PaintEngine::Update`).
    use layout::result::PaintFragmentCursor;
    use layout::LayoutEngine;
    use std::sync::Arc;

    /// LocalFrameView::UpdateLifecyclePhases up to kPaintClean over the
    /// engine's resident LayoutView result, with a new PaintEngine (no paint
    /// cache), as the Page's paint step runs it.
    pub(crate) fn PaintCurrentLayout(
        engine: &LayoutEngine,
        document: &layout::lifecycle::LayoutDocument,
    ) -> Arc<paint::artifact::PaintArtifact> {
        let layout = engine
            .GetLayoutResult()
            .expect("Paint borrows the resident LayoutView result");
        let _svg_resources = engine.Pointer().SVGResourceQueryScope();
        let mut paint_engine = paint::PaintEngine::new();
        paint_engine
            .Update(
                paint::PaintUpdateInput {
                    layout: &layout,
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
        let layout = engine
            .GetLayoutResult()
            .expect("client rects read the resident LayoutView result");
        paint::testing::FragmentClientRectsByNode(layout.PaintCursor())
            .remove(&node_id)
            .unwrap_or_default()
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
}

#[cfg(test)]
mod tests {
    use super::test_support::{FindFragment, RasterizeCurrentLayout};
    use super::*;
    use dom::persistent_document::DOMNodeType;
    use layout::result::PaintFragmentCursor;
    use layout::testing::LayoutObject;
    use layout::mutation::LayoutMutation;

    fn resolve(owner: &mut DOM) {
        resolve_for(owner, 800, 600);
    }
    fn resolve_for(owner: &mut DOM, width: u32, height: u32) {
        crate::page::lifecycle::style_step::ResolveLayoutStyles(
            owner,
            &crate::CreateBrowserConstraints(width, height),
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
            let cs = crate::CreateBrowserConstraints(320, 200);
            let mut fragments = LayoutPersistentDocument(
                &mut engine,
                &mut owner,
                &UserInteractionState::default(),
                &cs,
            );
            owner.GetDocumentMut().StyleStateMut().impact = Default::default();
            let index = dom_id(&owner, "s");
            let id = owner.GetDocument().Node(index).Id();
            let origin = fragment(&fragments, id).paint.LastCullRectUpdateScrollPosition();
            let offset = Offset { x: 0.0, y: 700.0 };
            engine.ScrollMut().SetScrollOffset(id, offset, layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic);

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
            let cs = crate::CreateBrowserConstraints(320, 200);
            engine.Apply(owner.GetDocument(), LayoutMutation::Constraints(&cs));
            let interaction = UserInteractionState::default();
            let root =
                crate::test_thread::BuildDOMProjection(&mut owner, &interaction, &mut engine);
            let same_root =
                crate::test_thread::BuildDOMProjection(&mut owner, &interaction, &mut engine);
            assert_eq!(root, same_root);
            let stats = engine.Pointer().ResidentLayoutTree().unwrap().UpdateStats();
            assert!(stats.reused >= 3, "{stats:?}");
            assert_eq!((stats.created, stats.updated, stats.removed), (0, 0, 0));
            // Document no longer roots native objects. Engine independently
            // keeps the input tree and its constraints alive through GC/Layout.
            // Layout reads the live Document through its call-scoped lease
            // (LayoutObject::GetNode), so the Document outlives the Update,
            // as Blink's Document outlives its LayoutView.
            foundation::CollectLayoutHeapForTesting();
            assert_eq!(
                engine.Pointer().ResidentLayoutTree().unwrap().Root() as *const LayoutObject,
                root.cast_const()
            );
            engine.Update(owner.GetDocument(), layout::lifecycle::Until::PrePaint);
            assert_eq!(engine.GetLayoutResult().unwrap().PaintCursor().ViewSize().width, 320.0);
            assert!(!engine
                .Pointer().ResidentLayoutTree()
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
            let constraints = crate::CreateBrowserConstraints(320, 200);
            let interaction = UserInteractionState::default();

            assert!(LayoutDocumentWithEngineAtStage(
                &mut engine,
                &mut owner,
                &interaction,
                &constraints,
                layout::lifecycle::LayoutUpdateKind::Paint,
            ));
            let first = engine.GetLayoutResult().unwrap().Handle().clone();
            owner.GetDocumentMut().StyleStateMut().impact = Default::default();

            assert!(!LayoutDocumentWithEngineAtStage(
                &mut engine,
                &mut owner,
                &interaction,
                &constraints,
                layout::lifecycle::LayoutUpdateKind::Paint,
            ));
            let second = engine.GetLayoutResult().unwrap().Handle().clone();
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
            let cs = crate::CreateBrowserConstraints(320, 200);
            crate::page::lifecycle::style_step::ResolveLayoutStyles(&mut owner, &cs);
            let registry = crate::CreateLayoutRegistry();
            let mut fragments = LayoutPersistentDocument(
                &mut engine,
                &mut owner,
                &UserInteractionState::default(),
                &cs,
            );
            owner.GetDocumentMut().StyleStateMut().impact = Default::default();
            let index = dom_id(&owner, "s");
            let id = owner.GetDocument().Node(index).Id();

            let root =
                engine.Pointer().ResidentLayoutTree().unwrap().Root() as *const LayoutObject as *mut LayoutObject;
            let before = cached(root);
            let object = native(root, id);
            let object_result = cached(object);
            for offset in [
                Offset { x: 25.0, y: 30.0 },
                Offset { x: 100.0, y: 80.0 },
                Offset::default(),
            ] {
                engine.ScrollMut().SetScrollOffset(id, offset, layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic);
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
                fresh_engine.ScrollMut().SetScrollOffset(
                    id,
                    offset,
                    layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic,
                );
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
                let cs = crate::CreateBrowserConstraints(320, 200);
                let mut fragments = LayoutPersistentDocument(
                    &mut engine,
                    &mut owner,
                    &UserInteractionState::default(),
                    &cs,
                );
                owner.GetDocumentMut().StyleStateMut().impact = Default::default();
                let index = dom_id(&owner, "s");
                let id = owner.GetDocument().Node(index).Id();
                let offset = Offset { x: 0.0, y: 10.0 };
                engine.ScrollMut().SetScrollOffset(id, offset, layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic);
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
                    let cs = crate::CreateBrowserConstraints(320, 200);
                    let registry = crate::CreateLayoutRegistry();
                    let mut persistent = LayoutPersistentDocument(
                        &mut engine,
                        &mut owner,
                        &UserInteractionState::default(),
                        &cs,
                    );

                    let root = engine.Pointer().ResidentLayoutTree().unwrap().Root() as *const LayoutObject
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
                        engine.ScrollMut().SetScrollOffset(scroller_id, offset, layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic);
                        // The full normal lifecycle still synchronizes the tree and calls Layout.
                        if step == 0 {
                            persistent = LayoutPersistentDocument(
                                &mut engine,
                                &mut owner,
                                &UserInteractionState::default(),
                                &cs,
                            );
                        } else {
                            owner.GetDocumentMut().StyleStateMut().impact = Default::default();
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
                        fresh_engine.ScrollMut().SetScrollOffset(
                            scroller_id,
                            offset,
                            layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic,
                        );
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
            let cs = crate::CreateBrowserConstraints(320, 200);
            LayoutPersistentDocument(
                &mut engine,
                &mut owner,
                &UserInteractionState::default(),
                &cs,
            );
            // The resident result is live: paint it before the mutation.
            let before = RasterizeCurrentLayout(&engine, owner.GetDocument(), 320, 200);
            let root =
                engine.Pointer().ResidentLayoutTree().unwrap().Root() as *const LayoutObject as *mut LayoutObject;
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
            let cs = crate::CreateBrowserConstraints(320, 200);
            LayoutPersistentDocument(
                &mut engine,
                &mut owner,
                &UserInteractionState::default(),
                &cs,
            );
            let a = dom_id(&owner, "a");
            for color in ["red", "transparent"] {
                owner.GetDocumentMut().StyleStateMut().impact = Default::default();
                owner.GetDocumentMut().SetAttribute(
                    a,
                    DOMAttribute {
                        local_name: "style".into(),
                        value: format!("background-color:{color}"),
                        ..Default::default()
                    },
                );
                resolve(&mut owner);
                assert!(owner.GetDocument().StyleState().impact.layout);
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
            let cs = crate::CreateBrowserConstraints(320, 200);
            engine.Apply(owner.GetDocument(), LayoutMutation::Constraints(&cs));
            let root = crate::test_thread::BuildDOMProjection(
                &mut owner,
                &UserInteractionState::default(),
                &mut engine,
            );

            engine.Update(owner.GetDocument(), layout::lifecycle::Until::PrePaint);
            let a_id = owner.GetDocument().Node(dom_id(&owner, "a")).Id();
            let a = native(root, a_id);
            let result = cached(root);
            let a_result = cached(a);
            let style = unsafe { &*a }.StyleRef() as *const _;
            let heap = foundation::LayoutHeapAllocationCountForTesting();
            foundation::CollectLayoutHeapForTesting();
            let root_again = crate::test_thread::BuildDOMProjection(
                &mut owner,
                &UserInteractionState::default(),
                &mut engine,
            );
            assert_eq!(root, root_again);
            assert_eq!(a, native(root_again, a_id));
            assert_eq!(style, unsafe { &*a }.StyleRef() as *const _);
            let stats = engine.Pointer().ResidentLayoutTree().unwrap().UpdateStats().clone();
            assert!(stats.reused >= 5, "{stats:?}");
            assert_eq!((stats.created, stats.updated, stats.removed), (0, 0, 0));
            engine.Update(owner.GetDocument(), layout::lifecycle::Until::PrePaint);
            assert_eq!(result, cached(root), "root must hit layout cache");
            assert_eq!(a_result, cached(a), "child must hit layout cache");
            foundation::CollectLayoutHeapForTesting();
            assert_eq!(
                heap,
                foundation::LayoutHeapAllocationCountForTesting(),
                "no-op pass must not grow the native heap"
            );
            let snapshot = engine
                .GetLayoutResult()
                .expect("successful layout has fragments");
            assert_eq!(fragment(&snapshot, a_id).ViewSize().width, 80.0);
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
            let cs = crate::CreateBrowserConstraints(320, 200);
            engine.Apply(owner.GetDocument(), LayoutMutation::Constraints(&cs));
            let root = crate::test_thread::BuildDOMProjection(
                &mut owner,
                &UserInteractionState::default(),
                &mut engine,
            );
            engine.Update(owner.GetDocument(), layout::lifecycle::Until::PrePaint);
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
            engine.Update(owner.GetDocument(), layout::lifecycle::Until::PrePaint);
            let snapshot = engine
                .GetLayoutResult()
                .expect("successful layout has fragments");
            assert_eq!(fragment(&snapshot, a_id).ViewSize().width, 120.0);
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
            assert_eq!(b, native(again, b_id));
            engine.Update(owner.GetDocument(), layout::lifecycle::Until::PrePaint);
            let snapshot = engine
                .GetLayoutResult()
                .expect("successful layout has fragments");
            assert!(fragment(&snapshot, b_id).ViewOffsetInContainer().y < fragment(&snapshot, a_id).ViewOffsetInContainer().y);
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
            engine.Update(owner.GetDocument(), layout::lifecycle::Until::PrePaint);
            foundation::CollectLayoutHeapForTesting();
            assert!(
                removed.Get().is_null(),
                "detached object must be collectible while the engine remains alive"
            );
            let snapshot = engine
                .GetLayoutResult()
                .expect("successful layout has fragments");
            assert_eq!(fragment(&snapshot, a_id).ViewSize().width, 120.0);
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
            let cs = crate::CreateBrowserConstraints(320, 200);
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
            let cs = crate::CreateBrowserConstraints(320, 200);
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
            let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                LayoutPersistentDocument(
                    &mut engine,
                    &mut owner,
                    &UserInteractionState::default(),
                    &cs,
                )
            }));
            assert!(failed.is_err());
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
                &crate::CreateBrowserConstraints(320, 200),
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
            let cs = crate::CreateBrowserConstraints(320, 200);
            crate::page::lifecycle::style_step::ResolveLayoutStyles(&mut owner, &cs);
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
            crate::page::lifecycle::style_step::ResolveLayoutStyles(&mut second, &cs);
            LayoutPersistentDocument(&mut second_engine, &mut second, &interaction, &cs);
            assert!(
                traces.get() > before,
                "new allocations still require collection at lifecycle end"
            );
            std::hint::black_box(anchor);
        });
    }
}
