//! Page assembly of call-scoped resident pointer geometry queries.
use super::*;
use foundation::{gfx, LayoutUnit, PhysicalSize, TouchAction};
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
        if !state.layout_engine.borrow().Query().HasCompletedLayoutForHitTest()
            || !state.DocumentLifecycle().IsActive()
        {
            return Err(PointerGeometryError::NoLayout);
        }
        // The same synchronous lifecycle barrier used by native geometry
        // bindings completes before borrowing a source output or running JS.
        state.EnsureLayoutOutput();
        // LocalFrameView's pre-paint lifecycle commits FrameSelection's
        // pending LayoutSelection before context-menu queries read the native
        // per-LayoutText selection bits and endpoint offsets.
        let pending_selection = state
            .layout_editing
            .selections
            .layout_selection
            .borrow()
            .HasPendingSelection();
        if pending_selection {
            let selection = PageMouseFrameGeometry::CurrentSelection(&state);
            let document = state.document.borrow();
            interaction::embedder::editing::CommitLayoutSelectionForFocus(
                document.GetDocument(),
                &mut state.layout_engine.borrow_mut(),
                selection,
                false,
            );
        }
        let resident_hit_test_ready = {
            let layout = state.layout_engine.borrow();
            layout
                .GetLayoutResult()
                .and_then(|result| PaintFragmentCursor::TryFromHandle(result.Handle()))
                .is_some_and(|fragments| {
                    // PrePaint clears the flags of every object it visits
                    // (pre_paint_tree_walk.cc:1584-1585), so a descendant
                    // hit-test bit left on the LayoutView means a resident
                    // node below changed its layout or wheel-handler region
                    // after the last walk. Run PrePaint first, as
                    // UpdateLifecycleToPrePaintClean would.
                    !fragments
                        .PaintData()
                        .paint
                        .LivePrePaintInvalidation()
                        .is_some_and(|bits| bits.descendant_hit_test_inputs())
                        && state
                            .paint_engine
                            .borrow()
                            .Query()
                            .ResidentHitTest(fragments)
                            .is_some()
                })
        };
        // LayoutView::HitTest updates the same LocalFrameView lifecycle to
        // PrePaintClean before its resident layer query. This records no
        // display list and publishes no CompositorFrame.
        if state.DocumentLifecycle().GetState()
            < dom::document_lifecycle::LifecycleState::PrePaintClean
            || state.local_frames.get().unwrap().NeedsLifecycle()
            || !resident_hit_test_ready
        {
            let mut layout = state.layout_engine.borrow_mut();
            if !crate::persistent_layout::PublishPaintDataWithEngine(
                &mut layout,
                &mut state.document.borrow_mut(),
                &state.interaction.borrow(),
            ) {
                return Err(PointerGeometryError::NoLayout);
            }
            drop(layout);
            let children = state
                .local_frames
                .get()
                .unwrap()
                .PreparePaint(&state.layout_engine.borrow())
                .map_err(|_| PointerGeometryError::NoLayout)?;
            {
                let layout = state.layout_engine.borrow();
                // LayoutView::GetPhysicalFragment(0), borrowed for this PrePaint.
                let output = layout
                    .GetLayoutResult()
                    .ok_or(PointerGeometryError::NoLayout)?;
                let child_layouts = children
                    .iter()
                    .map(|child| child.runtime.layout.borrow())
                    .collect::<Vec<_>>();
                let child_outputs =
                    super::local_frame::LocalFrameDomain::ChildLayoutResults(&child_layouts);
                let child_documents =
                    super::local_frame::LocalFrameDomain::ChildDocuments(&children);
                let views = super::local_frame::LocalFrameDomain::PaintInputs(
                    &output,
                    &layout,
                    &children,
                    &child_layouts,
                    &child_outputs,
                    &child_documents,
                );
                let dom = state.document.borrow();
                state.SyncVisualViewportPaintState();
                // The PrePaint below consumes the dirty bits Paint marks for
                // the new blocking wheel targets; nothing is scheduled.
                let _consumed_by_pre_paint = state.ApplyPaintMutation(
                    paint::PaintMutation::BlockingWheelEventHandlersChanged(
                        super::local_frame_scroll::InteractionScrollOwner::Root(Rc::downgrade(
                            &state,
                        ))
                        .BlockingWheelTargets(),
                    ),
                );
                // PublishPaintDataWithEngine drains the pending typed layout
                // mutations before proving that the resident geometry can be
                // retained. That drain is allowed to schedule layout and
                // rewind the Document from LayoutClean to StyleClean. Only
                // advance the retained-geometry lifecycle after every input
                // refresh has completed and the paint output exists.
                if state.DocumentLifecycle().GetState()
                    == dom::document_lifecycle::LifecycleState::StyleClean
                {
                    state
                        .DocumentLifecycle()
                        .AdvanceTo(dom::document_lifecycle::LifecycleState::LayoutClean);
                }
                // LocalFrameView::UpdateAllLifecyclePhasesExceptPaint: a
                // kPrePaintClean read barrier; no Paint continues this walk.
                let lifecycle = PagePaintLifecycle(state.DocumentLifecycle());
                state.paint_engine.borrow_mut().Update(
                    paint::PaintUpdateInput {
                        layout: &output,
                        dom: dom.GetDocument(),
                        frames: Some(views.as_slice()),
                        editing: Default::default(),
                        lifecycle: Some(&lifecycle),
                        document: None,
                    },
                    paint::Until::PrePaint,
                );
            }
            drop(children);
        }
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
        let document = state.document.Handle();
        // LayoutView::HitTest reads each LayoutObject's node on the
        // document's sequence (LayoutObject::GetNode).
        let _document_lease = super::LeaseLayoutDocument(&state.document);
        let layout = state.layout_engine.borrow();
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
            .style_engine
            .borrow()
            .Query()
            .ChildrenOrSiblingsAffectedByActiveOrHover(state.document.borrow().GetDocument(), node);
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
