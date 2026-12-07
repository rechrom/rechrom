//! LocalFrameView's call-scoped resident pointer geometry queries, served by
//! the frame's `FrameClient` (PagePointerGeometry, ResidentQueryViewport).
use super::local_frame::LocalFrame;
use super::*;
use foundation::{ LayoutUnit, PhysicalSize, TouchAction};
use interaction::embedder::hit_test::{
    FramePointerFrame, PagePointerGeometry, PointerGeometryError, PointerHit,
    PreparedPointerHitTest,
};
use interaction::embedder::hit_test::{
    HitTestLocation,
    TouchAdjustmentCandidateType,
    ResidentQueryViewport,
    touch_adjustment::{self},
};

/// The Document `client` serves, current or not: the main frame's current
/// Document, or the iframe Document the client was bound to.
pub(super) fn ClientDocument(client: &FrameClient) -> Option<Rc<FrameDocument>> {
    match &client.document {
        None => client.Frame()?.CurrentDocument(),
        Some(bound) => bound.upgrade(),
    }
}

/// LocalFrameView's owners: the frame and the Document `client` serves while
/// that Document is still the frame's current, attached one (an iframe's
/// bound Document) and the frame has a Page (LocalFrame::GetPage).
pub(super) fn ClientOwners(
    client: &FrameClient,
) -> Result<(Rc<LocalFrame>, Rc<FrameDocument>), PointerGeometryError> {
    let frame = client.Frame().ok_or(PointerGeometryError::Detached)?;
    let doc = ClientDocument(client).ok_or(PointerGeometryError::Detached)?;
    if client.document.is_some() && !frame.IsCurrentRuntime(&doc) {
        return Err(PointerGeometryError::Detached);
    }
    frame.Page().ok_or(PointerGeometryError::Detached)?;
    Ok((frame, doc))
}

/// A shared handle on the same frame client, for the services a query hands
/// on as `Rc<dyn …>` (the hit node's editing positions, selection views).
pub(super) fn SharedClient(client: &FrameClient) -> Rc<FrameClient> {
    Rc::new(FrameClient {
        frame: client.frame.clone(),
        document: client.document.clone(),
    })
}

/// The main frame's client of `page` (Page::MainFrame), inert once the Page
/// is gone.
pub(super) fn MainFrameClient(page: &Weak<PageState>) -> Rc<FrameClient> {
    match page.upgrade() {
        Some(page) => FrameClient::For(&page.FrameTree().main_frame),
        None => Rc::new(FrameClient {
            frame: Weak::new(),
            document: None,
        }),
    }
}

/// LayoutView::HitTest updates the local root's LocalFrameView lifecycle to
/// PrePaintClean before its resident layer query; a child frame's query
/// prepares the same local-root lifecycle.
pub(super) fn PreparePointerLifecycle(client: &FrameClient) -> Result<(), PointerGeometryError> {
    let state = client.Page().ok_or(PointerGeometryError::Detached)?;
    let has_layout = state
        .FrameTree()
        .main_frame
        .CurrentDocument()
        .ok_or(PointerGeometryError::Detached)?
        .layout
        .borrow()
        .Query()
        .HasCompletedLayoutForHitTest();
    if !has_layout
        || !state.DocumentLifecycle().IsActive()
    {
        return Err(PointerGeometryError::NoLayout);
    }
    // The same synchronous lifecycle barrier used by native geometry
    // bindings completes before borrowing a source output or running JS.
    state.EnsureLayoutOutput();
    // LayoutView::HitTest updates the LocalFrameView lifecycle to
    // PrePaintClean before its resident layer query.
    super::lifecycle::UpdateLifecycleToPrePaintClean(&state)
        .ok_or(PointerGeometryError::NoLayout)?;
    Ok(())
}

/// LayoutView::HitTest over the client's frame after the lifecycle barrier.
pub(super) fn PointerQuery<T>(
    client: &FrameClient,
    read: impl FnOnce(&PreparedPointerHitTest<'_>) -> T,
) -> Result<T, PointerGeometryError> {
    ClientOwners(client)?;
    // Prepare the original local-root/child PrePaint owners as one lifecycle
    // barrier, then release all loans before a listener can run.
    PreparePointerLifecycle(client)?;
    PointerQueryNoLifecycleUpdate(client, read)
}

/// LayoutView::HitTestNoLifecycleUpdate over the client's frame.
pub(super) fn PointerQueryNoLifecycleUpdate<T>(
    client: &FrameClient,
    read: impl FnOnce(&PreparedPointerHitTest<'_>) -> T,
) -> Result<T, PointerGeometryError> {
    let (frame, doc) = ClientOwners(client)?;
    QueryFrame(&frame, &doc, client, SharedClient(client), read)
}

/// The main frame's PagePointerGeometry, held by Page code that has not yet
/// moved to the main frame's `FrameClient`; every call is the client's.
pub(super) struct PagePointerGeometryProvider(pub(super) std::rc::Weak<PageState>);
impl PagePointerGeometryProvider {
    fn Client(&self) -> Rc<FrameClient> {
        MainFrameClient(&self.0)
    }
    pub(super) fn Query<T>(
        &self,
        read: impl FnOnce(&PreparedPointerHitTest<'_>) -> T,
    ) -> Result<T, PointerGeometryError> {
        PointerQuery(&self.Client(), read)
    }
    pub(super) fn QueryNoLifecycleUpdate<T>(
        &self,
        read: impl FnOnce(&PreparedPointerHitTest<'_>) -> T,
    ) -> Result<T, PointerGeometryError> {
        PointerQueryNoLifecycleUpdate(&self.Client(), read)
    }
}

/// LayoutView::HitTest over one frame's resident owners, the main frame's or
/// a child's, with the Page's PaintLayers and text settings (reached through
/// LocalFrame::GetPage). `doc` is `frame`'s Document; `viewport` is the
/// frame's view conversion to the root frame.
pub(super) fn QueryFrame<T>(
    frame: &super::local_frame::LocalFrame,
    doc: &FrameDocument,
    viewport: &dyn ResidentQueryViewport,
    editing_positions: Rc<dyn interaction::embedder::editing::ResidentEditingPositionQueries>,
    read: impl FnOnce(&PreparedPointerHitTest<'_>) -> T,
) -> Result<T, PointerGeometryError> {
    let page = frame.Page().ok_or(PointerGeometryError::Detached)?;
    let domain = frame.Tree().ok_or(PointerGeometryError::Detached)?;
    let document = doc.document.Handle();
    // LayoutView::HitTest reads each LayoutObject's node on the frame
    // document's sequence (LayoutObject::GetNode).
    let _document_lease = super::LeaseLayoutDocument(&doc.document);
    let layout = doc.layout.borrow();
    let output = layout.Query().Output().ok_or(PointerGeometryError::NoLayout)?;
    let retained = layout
        .GetLayoutResult()
        .ok_or(PointerGeometryError::NoLayout)?;
    let fragments = PaintFragmentCursor::TryFromHandle(retained.Handle())
        .ok_or(PointerGeometryError::NoLayout)?;
    let paint = page.paint_engine.borrow();
    let text_settings = page.interaction_text_settings.borrow();
    let query = PreparedPointerHitTest {
        document: &document,
        layout: output,
        fragments,
        paint: paint.Query(),
        paths: &paint_skia::path_hit_test::SkiaPathHitTestFactory,
        child_frames: &super::local_frame::LocalFrameQueries {
            domain: &domain,
            paint: &paint,
        },
        viewport,
        text_settings: text_settings.as_ref(),
        native_paths: Arc::new(paint_skia::svg_shape_path::SkiaNativePathFactory),
        editing_positions,
    };
    Ok(read(&query))
}

/// StyleEngine's ChildrenOrSiblingsAffectedByActiveOrHover over one frame's
/// Document.
pub(super) fn ChildrenOrSiblingsAffectedByActiveOrHover(doc: &FrameDocument, node: u64) -> bool {
    let affected = doc
        .style
        .borrow()
        .Query()
        .ChildrenOrSiblingsAffectedByActiveOrHover(doc.document.borrow().GetDocument(), node);
    affected
}

/// LocalFrameView's conversions to the root frame and the VisualViewport.
impl ResidentQueryViewport for FrameClient {
    fn RootFrameToVisualViewport(&self, point: gfx::Point) -> gfx::Point {
        point
    }
    fn LocalFramePointToRootFrame(&self, point: gfx::Point) -> gfx::Point {
        // LocalFrameView::ConvertToRootFrame: the root frame view
        // (ParentFrameView() == nullptr) is the identity.
        if self.IsMainFrame() {
            return point;
        }
        interaction::embedder::event_handler::MouseFrameGeometry::NonLocatedPointToRootFrame(self, point)
            .expect("prepared child FrameView")
    }
    fn LocalFrameRectToRootFrame(&self, rect: gfx::Rect) -> gfx::Rect {
        if self.IsMainFrame() {
            return rect;
        }
        interaction::embedder::event_handler::MouseFrameGeometry::NonLocatedRectToRootFrame(self, rect)
            .expect("prepared child FrameView")
    }
}

impl PagePointerGeometry for FrameClient {
    fn EventHandlerHitTestNode(
        &self,
        node: u64,
    ) -> Result<
        Option<interaction::embedder::hit_test::HitTestNode>,
        PointerGeometryError,
    > {
        PointerQueryNoLifecycleUpdate(self, |query| query.EventHandlerHitTestNode(node))
    }
    fn EventHandlerAbsoluteToLocalPoint(
        &self,
        node: u64,
        location: &HitTestLocation,
    ) -> Result<HitTestLocation, PointerGeometryError> {
        PointerQueryNoLifecycleUpdate(self, |query| {
            query.EventHandlerAbsoluteToLocalPoint(node, location)
        })
    }
    fn EventHandlerHitTestNoLifecycleUpdate(
        &self,
        location: HitTestLocation,
        bits: u32,
    ) -> Result<PointerHit, PointerGeometryError> {
        PointerQueryNoLifecycleUpdate(self, |query| query.HitTestInLocalFrame(location, bits))?
            .map_err(PointerGeometryError::Resident)
    }
    fn PrepareLifecycleExceptPaint(&self) -> Result<(), PointerGeometryError> {
        ClientOwners(self)?;
        PreparePointerLifecycle(self)
    }
    fn InteractionTextSettings(
        &self,
    ) -> Option<interaction::embedder::hit_test::InteractionTextSettings> {
        let (frame, _) = ClientOwners(self).ok()?;
        let page = frame.Page()?;
        let settings = page.interaction_text_settings.borrow().clone();
        settings
    }
    fn ChildrenOrSiblingsAffectedByActiveOrHover(&self, node: u64) -> bool {
        ClientOwners(self)
            .is_ok_and(|(_, doc)| ChildrenOrSiblingsAffectedByActiveOrHover(&doc, node))
    }
    fn HitTest(
        &self,
        location: HitTestLocation,
        bits: u32,
    ) -> Result<PointerHit, PointerGeometryError> {
        // The local root's EventHandler hit-tests into child frame content
        // and forwards to the hit child frame (event_handler.cc); a child
        // frame's own queries stay in that frame.
        let hit = if self.IsMainFrame() {
            PointerQuery(self, |query| query.HitTest(location, bits))?
        } else {
            PointerQuery(self, |query| query.HitTestInLocalFrame(location, bits))?
        };
        hit.map_err(PointerGeometryError::Resident)
    }
    fn HitTestInLocalFrame(
        &self,
        location: HitTestLocation,
        bits: u32,
    ) -> Result<PointerHit, PointerGeometryError> {
        PointerQuery(self, |query| query.HitTestInLocalFrame(location, bits))?
            .map_err(PointerGeometryError::Resident)
    }
    fn HitTestAdjustmentRect(
        &self,
        point: gfx::PointF,
        size: PhysicalSize,
    ) -> Result<PointerHit, PointerGeometryError> {
        PointerQuery(self, |query| query.HitTestAdjustmentRect(point, size))?
            .map_err(PointerGeometryError::Resident)
    }
    fn BestTouchAdjustment(
        &self,
        kind: TouchAdjustmentCandidateType,
        hit: &PointerHit,
        facts: &FramePointerFrame<'_, '_>,
    ) -> Result<Option<(u64, gfx::Point)>, PointerGeometryError> {
        PointerQuery(self, |query| query.BestTouchAdjustment(kind, hit, facts))?
    }
    fn EffectiveTouchAction(&self, node: u64, stylus: bool) -> TouchAction {
        PointerQuery(self, |query| query.EffectiveTouchAction(node, stylus))
            .unwrap_or(TouchAction::kAuto)
    }
    fn DeviceScaleFactor(&self) -> f32 {
        // The frame's ConstraintSpace (the main frame shares the Page's).
        ClientOwners(self).map_or(1.0, |(_, doc)| {
            doc.constraints.borrow().device_pixel_ratio as f32
        })
    }
    fn PageScaleFactor(&self) -> f32 {
        ClientOwners(self)
            .ok()
            .and_then(|(frame, _)| frame.Page())
            .map_or(1.0, |page| page.web_view_zoom.borrow().Scale())
    }
    fn GetHitTestRectForAdjustment(&self, width: f32, height: f32) -> PhysicalSize {
        touch_adjustment::GetHitTestRectForAdjustment(
            PhysicalSize::new(
                LayoutUnit::from_f64(width as f64),
                LayoutUnit::from_f64(height as f64),
            ),
            PagePointerGeometry::DeviceScaleFactor(self),
            1.0,
            PagePointerGeometry::PageScaleFactor(self),
        )
    }
}

impl PagePointerGeometry for PagePointerGeometryProvider {
    fn EventHandlerHitTestNode(
        &self,
        node: u64,
    ) -> Result<
        Option<interaction::embedder::hit_test::HitTestNode>,
        PointerGeometryError,
    > {
        PagePointerGeometry::EventHandlerHitTestNode(&*self.Client(), node)
    }
    fn EventHandlerAbsoluteToLocalPoint(
        &self,
        node: u64,
        location: &HitTestLocation,
    ) -> Result<HitTestLocation, PointerGeometryError> {
        PagePointerGeometry::EventHandlerAbsoluteToLocalPoint(&*self.Client(), node, location)
    }
    fn EventHandlerHitTestNoLifecycleUpdate(
        &self,
        location: HitTestLocation,
        bits: u32,
    ) -> Result<PointerHit, PointerGeometryError> {
        PagePointerGeometry::EventHandlerHitTestNoLifecycleUpdate(&*self.Client(), location, bits)
    }
    fn PrepareLifecycleExceptPaint(&self) -> Result<(), PointerGeometryError> {
        PagePointerGeometry::PrepareLifecycleExceptPaint(&*self.Client())
    }
    fn InteractionTextSettings(
        &self,
    ) -> Option<interaction::embedder::hit_test::InteractionTextSettings> {
        PagePointerGeometry::InteractionTextSettings(&*self.Client())
    }
    fn ChildrenOrSiblingsAffectedByActiveOrHover(&self, node: u64) -> bool {
        PagePointerGeometry::ChildrenOrSiblingsAffectedByActiveOrHover(&*self.Client(), node)
    }
    fn HitTest(
        &self,
        location: HitTestLocation,
        bits: u32,
    ) -> Result<PointerHit, PointerGeometryError> {
        PagePointerGeometry::HitTest(&*self.Client(), location, bits)
    }
    fn HitTestInLocalFrame(
        &self,
        location: HitTestLocation,
        bits: u32,
    ) -> Result<PointerHit, PointerGeometryError> {
        PagePointerGeometry::HitTestInLocalFrame(&*self.Client(), location, bits)
    }
    fn HitTestAdjustmentRect(
        &self,
        point: gfx::PointF,
        size: PhysicalSize,
    ) -> Result<PointerHit, PointerGeometryError> {
        PagePointerGeometry::HitTestAdjustmentRect(&*self.Client(), point, size)
    }
    fn BestTouchAdjustment(
        &self,
        kind: TouchAdjustmentCandidateType,
        hit: &PointerHit,
        facts: &FramePointerFrame<'_, '_>,
    ) -> Result<Option<(u64, gfx::Point)>, PointerGeometryError> {
        PagePointerGeometry::BestTouchAdjustment(&*self.Client(), kind, hit, facts)
    }
    fn EffectiveTouchAction(&self, node: u64, stylus: bool) -> TouchAction {
        PagePointerGeometry::EffectiveTouchAction(&*self.Client(), node, stylus)
    }
    fn DeviceScaleFactor(&self) -> f32 {
        PagePointerGeometry::DeviceScaleFactor(&*self.Client())
    }
    fn PageScaleFactor(&self) -> f32 {
        PagePointerGeometry::PageScaleFactor(&*self.Client())
    }
    fn GetHitTestRectForAdjustment(&self, width: f32, height: f32) -> PhysicalSize {
        PagePointerGeometry::GetHitTestRectForAdjustment(&*self.Client(), width, height)
    }
}
