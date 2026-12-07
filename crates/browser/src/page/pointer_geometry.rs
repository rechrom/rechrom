//! Page assembly of call-scoped resident pointer geometry queries.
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

pub(super) struct PagePointerGeometryProvider(pub(super) std::rc::Weak<PageState>);
struct RootViewport;
impl ResidentQueryViewport for RootViewport {
    fn RootFrameToVisualViewport(&self, point: gfx::Point) -> gfx::Point {
        point
    }
}
impl PagePointerGeometryProvider {
    fn Prepare(&self) -> Result<Rc<PageState>, PointerGeometryError> {
        let state = self.0.upgrade().ok_or(PointerGeometryError::Detached)?;
        if !state.main.layout.borrow().Query().HasCompletedLayoutForHitTest()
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
        Ok(state)
    }
    pub(super) fn Query<T>(
        &self,
        read: impl FnOnce(&PreparedPointerHitTest<'_>) -> T,
    ) -> Result<T, PointerGeometryError> {
        self.Prepare()?;
        self.QueryNoLifecycleUpdate(read)
    }
    pub(super) fn QueryNoLifecycleUpdate<T>(
        &self,
        read: impl FnOnce(&PreparedPointerHitTest<'_>) -> T,
    ) -> Result<T, PointerGeometryError> {
        let state = self.0.upgrade().ok_or(PointerGeometryError::Detached)?;
        let document = state.main.document.Handle();
        // LayoutView::HitTest reads each LayoutObject's node on the
        // document's sequence (LayoutObject::GetNode).
        let _document_lease = super::LeaseLayoutDocument(&state.main.document);
        let layout = state.main.layout.borrow();
        let output = layout.Query().Output().ok_or(PointerGeometryError::NoLayout)?;
        let retained = layout
            .GetLayoutResult()
            .ok_or(PointerGeometryError::NoLayout)?;
        let fragments = PaintFragmentCursor::TryFromHandle(retained.Handle())
            .ok_or(PointerGeometryError::NoLayout)?;
        let paint = state.paint_engine.borrow();
        let text_settings = state.interaction_text_settings.borrow();
        let query = PreparedPointerHitTest {
            document: &document,
            layout: output,
            fragments,
            paint: paint.Query(),
            paths: &paint_skia::path_hit_test::SkiaPathHitTestFactory,
            child_frames: &super::local_frame::LocalFrameQueries {
                domain: state.local_frames.get().unwrap(),
                paint: &paint,
            },
            viewport: &RootViewport,
            text_settings: text_settings.as_ref(),
            native_paths: Arc::new(paint_skia::svg_shape_path::SkiaNativePathFactory),
            editing_positions: Rc::new(
                super::resident_editing_positions::PageResidentEditingPositions(self.0.clone()),
            ),
        };
        Ok(read(&query))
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
        self.QueryNoLifecycleUpdate(|query| query.EventHandlerHitTestNode(node))
    }
    fn EventHandlerAbsoluteToLocalPoint(
        &self,
        node: u64,
        location: &HitTestLocation,
    ) -> Result<HitTestLocation, PointerGeometryError> {
        self.QueryNoLifecycleUpdate(|query| query.EventHandlerAbsoluteToLocalPoint(node, location))
    }
    fn EventHandlerHitTestNoLifecycleUpdate(
        &self,
        location: HitTestLocation,
        bits: u32,
    ) -> Result<PointerHit, PointerGeometryError> {
        self.QueryNoLifecycleUpdate(|query| query.HitTestInLocalFrame(location, bits))?
            .map_err(PointerGeometryError::Resident)
    }
    fn PrepareLifecycleExceptPaint(&self) -> Result<(), PointerGeometryError> {
        self.Prepare().map(|_| ())
    }
    fn InteractionTextSettings(
        &self,
    ) -> Option<interaction::embedder::hit_test::InteractionTextSettings> {
        let state = self.0.upgrade()?;
        let settings = state.interaction_text_settings.borrow().clone();
        settings
    }
    fn ChildrenOrSiblingsAffectedByActiveOrHover(&self, node: u64) -> bool {
        let Some(state) = self.0.upgrade() else {
            return false;
        };
        let affected = state
            .main.style
            .borrow()
            .Query()
            .ChildrenOrSiblingsAffectedByActiveOrHover(state.main.document.borrow().GetDocument(), node);
        affected
    }
    fn HitTest(
        &self,
        location: HitTestLocation,
        bits: u32,
    ) -> Result<PointerHit, PointerGeometryError> {
        self.Query(|query| query.HitTest(location, bits))?
            .map_err(PointerGeometryError::Resident)
    }
    fn HitTestInLocalFrame(
        &self,
        location: HitTestLocation,
        bits: u32,
    ) -> Result<PointerHit, PointerGeometryError> {
        self.Query(|query| query.HitTestInLocalFrame(location, bits))?
            .map_err(PointerGeometryError::Resident)
    }
    fn HitTestAdjustmentRect(
        &self,
        point: gfx::PointF,
        size: PhysicalSize,
    ) -> Result<PointerHit, PointerGeometryError> {
        self.Query(|query| query.HitTestAdjustmentRect(point, size))?
            .map_err(PointerGeometryError::Resident)
    }
    fn BestTouchAdjustment(
        &self,
        kind: TouchAdjustmentCandidateType,
        hit: &PointerHit,
        facts: &FramePointerFrame<'_, '_>,
    ) -> Result<Option<(u64, gfx::Point)>, PointerGeometryError> {
        self.Query(|query| query.BestTouchAdjustment(kind, hit, facts))?
    }
    fn EffectiveTouchAction(&self, node: u64, stylus: bool) -> TouchAction {
        self.Query(|query| query.EffectiveTouchAction(node, stylus))
            .unwrap_or(TouchAction::kAuto)
    }
    fn DeviceScaleFactor(&self) -> f32 {
        self.0.upgrade().map_or(1.0, |state| {
            state.constraints.borrow().device_pixel_ratio as f32
        })
    }
    fn PageScaleFactor(&self) -> f32 {
        self.0
            .upgrade()
            .map_or(1.0, |state| state.web_view_zoom.borrow().Scale())
    }
    fn GetHitTestRectForAdjustment(&self, width: f32, height: f32) -> PhysicalSize {
        touch_adjustment::GetHitTestRectForAdjustment(
            PhysicalSize::new(
                LayoutUnit::from_f64(width as f64),
                LayoutUnit::from_f64(height as f64),
            ),
            self.DeviceScaleFactor(),
            1.0,
            self.PageScaleFactor(),
        )
    }
}
