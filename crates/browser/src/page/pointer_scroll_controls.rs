//! Leaf assembly of native scroll-control queries and source-owned effects.
use super::*;
use foundation::{ Persistent};
use interaction::{
    embedder::scroll::{PagePointerScrollControls, ScrollbarTimerKind},
    mutation::ScrollbarTimerTask,
};
use interaction::embedder::scroll::{ScrollbarGesture, ScrollbarThumbUse};
use layout::mutation::{LayoutMutation, PointerMutation};
use layout::{object::Scrollbar, queries::NativePointerResizeArea};
impl PageState {
    /// Document::UpdateStyleAndLayout for frame `token`'s Document, the main
    /// frame's included (FrameTree::EnsureFocusLayout walks the
    /// ancestors first); a failure reaches the PageClient.
    pub(super) fn EnsureFrameLayout(&self, token: u64) {
        let domain = self.FrameTree();
        if token == domain.root {
            // This Page is the local root: its own lifecycle, even while the
            // frame tree publishes a replacement root owner.
            self.EnsureLayoutOutput();
            return;
        }
        if let Err(error) = domain.EnsureFocusLayout(token) {
            self.client.borrow_mut().DidFail(&error.to_string());
        }
    }
    /// The scrollbar has no resident composited PaintedScrollbarLayer:
    /// Blink's ordinary targeted scrollbar paint invalidation, in the owning
    /// frame, then the pending compositor scroll offsets of that main frame.
    fn InvalidateCompositedScrollbarPaint(&self, element: foundation::CompositorElementId) {
        let frames = self.FrameTree();
        let requested_main_frame = frames.InvalidateCompositorScrollbarElement(element) || {
            let target = {
                let _document_lease = super::LeaseLayoutDocument(&self.main.document);
                let target = self.main.layout.borrow().Query().CompositorScrollbarOwner(element);
                target
            };
            let invalidated = target
                .is_some_and(|target| self.main.document.borrow_mut().InvalidatePaintForNode(target));
            if invalidated {
                self.ScheduleFrame();
            }
            invalidated
        };
        if requested_main_frame {
            frames.CommitCompositorScrollOffsets();
        }
    }
}
/// ScrollableArea::fade_overlay_scrollbars_timer_: one pending overlay fade
/// per scrollable area, keyed by the area's identity.
struct OverlayTimer {
    generation: u64,
    token: dom_values::popup_types::PopupTaskId,
    area: NativePointerResizeArea,
    /// The frame whose controls posted the fade; the entry ends with it.
    frame: Weak<super::local_frame::LocalFrame>,
}
// The fade timers live with their scrollable areas (Blink keeps the timer
// on the ScrollableArea), not on the frame's stateless client. The areas of
// every frame on this document sequence have distinct identities.
thread_local! {
    static OVERLAY_TIMERS: RefCell<HashMap<usize, OverlayTimer>> = RefCell::new(HashMap::new());
    static OVERLAY_GENERATION: Cell<u64> = const { Cell::new(0) };
}

/// The frame's owners for one pointer-control call.
fn PointerState(client: &FrameClient) -> PointerFrameState {
    // A child's owners resolve only while its Document is the frame's
    // current one.
    let (frame, doc) =
        super::pointer_geometry::ClientOwners(client).expect("pointer runtime was retired");
    let page = frame.Page().expect("live pointer scroll-control Page");
    let identity = frame.state.Identity();
    let child = (!frame.IsMainFrame()).then(|| (frame, doc.clone()));
    PointerFrameState {
        page,
        doc,
        identity,
        child,
    }
}

fn TimerTask(client: &FrameClient, task: ScrollbarTimerTask) -> super::popup_tasks::PageInteractionTask {
    // The main frame's scrollbar timers are the Page's own task; a child's
    // carry its frame identity and generation.
    if client.IsMainFrame() {
        super::popup_tasks::PageInteractionTask::Scrollbar(task)
    } else {
        let frame = client.Frame().expect("retained pointer Frame");
        super::popup_tasks::PageInteractionTask::ChildScrollbar {
            frame: frame.state.Identity(),
            generation: frame.generation.get(),
            task,
        }
    }
}

/// The main frame's scroll controls, held by Page code that has not yet
/// moved to the main frame's `FrameClient`; every call is the client's.
pub(super) struct PagePointerScrollControlsProvider(Rc<FrameClient>);
impl PagePointerScrollControlsProvider {
    pub(super) fn new(
        page: Weak<PageState>,
        _mouse: Rc<interaction::embedder::event_handler::MouseEventManagerState>,
    ) -> Self {
        // Page::MainFrame: these are the main frame's controls.
        Self(super::pointer_geometry::MainFrameClient(&page))
    }
}
impl PagePointerScrollControls for PagePointerScrollControlsProvider {
    fn MouseInScrollbarFrameRect(&self, owner: &Persistent<Scrollbar>) -> bool {
        PagePointerScrollControls::MouseInScrollbarFrameRect(&*self.0, owner)
    }
    fn MonotonicTimeMicros(&self) -> i64 {
        PagePointerScrollControls::MonotonicTimeMicros(&*self.0)
    }
    fn ScrollbarInteraction(
        &self,
        owner: &Persistent<Scrollbar>,
        event: layout::values::NativeScrollbarInteraction,
    ) -> io::Result<()> {
        PagePointerScrollControls::ScrollbarInteraction(&*self.0, owner, event)
    }
    fn RunOverlayFadeTimer(&self, task: ScrollbarTimerTask) {
        PagePointerScrollControls::RunOverlayFadeTimer(&*self.0, task)
    }
    fn PublishMacScrollbarAnimation(
        &self,
        owner: &Persistent<Scrollbar>,
        thumb: f32,
        track: f32,
        width: i32,
        thumb_dirty: bool,
        track_dirty: bool,
        hidden: Option<bool>,
    ) {
        PagePointerScrollControls::PublishMacScrollbarAnimation(
            &*self.0,
            owner,
            thumb,
            track,
            width,
            thumb_dirty,
            track_dirty,
            hidden,
        )
    }
    fn ScrollbarPaintArtifactCompositorNeedsUpdate(&self) {
        PagePointerScrollControls::ScrollbarPaintArtifactCompositorNeedsUpdate(&*self.0)
    }
    fn TargetThumbGeometry(&self, owner: &Persistent<Scrollbar>) -> (i32, i32) {
        PagePointerScrollControls::TargetThumbGeometry(&*self.0, owner)
    }
    fn StartScrollbarTimer(
        &self,
        delay: std::time::Duration,
        task: ScrollbarTimerTask,
    ) -> io::Result<u64> {
        PagePointerScrollControls::StartScrollbarTimer(&*self.0, delay, task)
    }
    fn CancelScrollbarTimer(&self, token: u64) {
        PagePointerScrollControls::CancelScrollbarTimer(&*self.0, token)
    }
    fn ScrollbarPointFromRootFrame(
        &self,
        owner: &Persistent<Scrollbar>,
        point: gfx::Point,
    ) -> gfx::Point {
        PagePointerScrollControls::ScrollbarPointFromRootFrame(&*self.0, owner, point)
    }
    fn InputEventsScaleFactor(&self) -> f32 {
        PagePointerScrollControls::InputEventsScaleFactor(&*self.0)
    }
    fn CountScrollbarUse(&self, feature: ScrollbarThumbUse) {
        PagePointerScrollControls::CountScrollbarUse(&*self.0, feature)
    }
    fn InjectScrollbarGesture(&self, request: ScrollbarGesture) -> io::Result<()> {
        PagePointerScrollControls::InjectScrollbarGesture(&*self.0, request)
    }
    fn ResizeAreaForNode(&self, node: u64) -> Option<NativePointerResizeArea> {
        PagePointerScrollControls::ResizeAreaForNode(&*self.0, node)
    }
    fn IsAbsolutePointInResizeControl(
        &self,
        area: &NativePointerResizeArea,
        point: gfx::Point,
    ) -> bool {
        PagePointerScrollControls::IsAbsolutePointInResizeControl(&*self.0, area, point)
    }
    fn SetInResizeMode(&self, area: &NativePointerResizeArea, value: bool) {
        PagePointerScrollControls::SetInResizeMode(&*self.0, area, value)
    }
    fn InResizeMode(&self, area: &NativePointerResizeArea) -> bool {
        PagePointerScrollControls::InResizeMode(&*self.0, area)
    }
    fn HasLayerAndLayoutBox(&self, area: &NativePointerResizeArea) -> bool {
        PagePointerScrollControls::HasLayerAndLayoutBox(&*self.0, area)
    }
    fn InitializeResizeTransform(
        &self,
        area: &NativePointerResizeArea,
        point: gfx::Point,
    ) -> gfx::Transform {
        PagePointerScrollControls::InitializeResizeTransform(&*self.0, area, point)
    }
    fn Resize(
        &self,
        area: &NativePointerResizeArea,
        point: gfx::Point,
        transform: &gfx::Transform,
    ) -> io::Result<()> {
        PagePointerScrollControls::Resize(&*self.0, area, point, transform)
    }
}
impl PagePointerScrollControls for FrameClient {
    fn MouseInScrollbarFrameRect(&self, owner: &Persistent<Scrollbar>) -> bool {
        // The frame's MouseEventManager (EventHandler::GetMouseEventManager).
        let Some(interaction) = super::local_frame_scroll::ClientInteraction(self) else {
            return false;
        };
        let point = interaction
            .SourceInputOwners()
            .mouse
            .LastKnownMousePositionInRootFrame();
        let point = PointerState(self).PointFromRoot(gfx::Point::new(
            point.x().floor() as i32,
            point.y().floor() as i32,
        ));
        let bar = unsafe { &*owner.Get() };
        bar.IsConnectedToScrollableArea() && bar.FrameRect().ContainsPoint(point)
    }
    fn MonotonicTimeMicros(&self) -> i64 {
        PointerState(self)
            .page
            .MainWindowPerformanceTiming()
            .MonotonicElapsed()
            .as_micros()
            .min(i64::MAX as u128) as i64
    }
    fn ScrollbarInteraction(
        &self,
        owner: &Persistent<Scrollbar>,
        event: layout::values::NativeScrollbarInteraction,
    ) -> io::Result<()> {
        let state = PointerState(self);
        // A Browser Page is an ordinary LocalFrame, including browser chrome.
        // It is not Blink's separate PagePopup widget.
        let update = state.Layout().borrow().Pointer().PointerScrollbarInteraction(
            unsafe { &*owner.Get() },
            event,
            false,
        );
        let Some((area, update)) = update else {
            return Ok(());
        };
        let identity = area.Identity();
        if update.stop_timer || update.schedule_after_us.is_some() {
            let timer = OVERLAY_TIMERS.with(|timers| timers.borrow_mut().remove(&identity));
            if let Some(timer) = timer {
                state.page.popup_tasks.Cancel(timer.token);
            }
        }
        if let Some(delay) = update.schedule_after_us {
            let generation = OVERLAY_GENERATION.with(|generation| {
                let next = generation
                    .get()
                    .checked_add(1)
                    .expect("overlay timer generation");
                generation.set(next);
                next
            });
            let document = state.page.main.document.borrow().GetDocument().RootHandle();
            let token = state.page.popup_tasks.Post(
                document,
                delay as f64 / 1_000_000.,
                TimerTask(self, ScrollbarTimerTask {
                    scrollbar_identity: identity,
                    generation,
                    kind: ScrollbarTimerKind::OverlayFade,
                }),
            );
            OVERLAY_TIMERS.with(|timers| {
                let mut timers = timers.borrow_mut();
                // A fade whose frame is gone ended with its frame.
                timers.retain(|_, timer| timer.frame.strong_count() != 0);
                timers.insert(
                    identity,
                    OverlayTimer {
                        generation,
                        token,
                        area,
                        frame: self.frame.clone(),
                    },
                );
            });
        }
        state.page.ScheduleFrame();
        Ok(())
    }
    fn RunOverlayFadeTimer(&self, task: ScrollbarTimerTask) {
        let timer = OVERLAY_TIMERS.with(|timers| {
            let mut timers = timers.borrow_mut();
            if !timers
                .get(&task.scrollbar_identity)
                .is_some_and(|timer| timer.generation == task.generation)
            {
                return None;
            }
            Some(
                timers
                    .remove(&task.scrollbar_identity)
                    .expect("live overlay task"),
            )
        });
        let Some(timer) = timer else {
            return;
        };
        let state = PointerState(self);
        state.Layout().borrow_mut().Apply(state.Document().borrow().GetDocument(), LayoutMutation::Pointer(
            PointerMutation::ScrollbarFadeTimerFired(&timer.area),
        ));
        state.page.ScheduleFrame();
    }
    fn PublishMacScrollbarAnimation(
        &self,
        owner: &Persistent<Scrollbar>,
        thumb: f32,
        track: f32,
        width: i32,
        thumb_dirty: bool,
        track_dirty: bool,
        hidden: Option<bool>,
    ) {
        let state = PointerState(self);
        let update = {
            let layout = state.Layout().borrow();
            layout.Pointer().PublishPointerMacScrollbarAnimation(
                unsafe { &*owner.Get() },
                thumb,
                track,
                width,
                thumb_dirty,
                track_dirty,
                hidden,
            )
        };
        if let Some(update) = update {
            // The composited scrollbar layer takes the values in this task
            // (S1b-8d); without one, Blink's targeted scrollbar paint
            // invalidation runs instead.
            if !state.page.ApplyScrollbarPaint(
                compositor_values::input_types::ElementId::new(
                    update.compositor_element_id.GetInternalValue(),
                ),
                update.painted_opacity,
                update.painted_thumb_width,
                update.needs_repaint,
            ) {
                state.page.InvalidateCompositedScrollbarPaint(foundation::CompositorElementId::new(
                    update.compositor_element_id.GetInternalValue(),
                ));
            }
            // Scrollbar visibility lives in the scroll property tree rather
            // than the painted layer snapshot. Admit only its native owner to
            // Paint; ordinary opacity/width animation stays compositor-direct.
            if update.hidden_changed {
                state.InvalidatePaintForNode(update.target_node_id);
            }
            state.page.ScheduleFrame();
        }
    }
    fn ScrollbarPaintArtifactCompositorNeedsUpdate(&self) {
        PointerState(self).page.ScheduleFrame();
    }
    fn TargetThumbGeometry(&self, owner: &Persistent<Scrollbar>) -> (i32, i32) {
        let state = PointerState(self);
        let scrollbar = unsafe { &*owner.Get() };
        let input = scrollbar
            .InputScrollState()
            .expect("connected source scrollbar");
        // The frame's ScrollAnimators, kept by its ScrollingUnit entry.
        let target = state
            .page
            .interaction_engine
            .Scrolling()
            .UserScrollAnimators(state.identity)
            .and_then(|animators| animators.Get(input.area_identity))
            .and_then(|animator| animator.Snapshot().desired_target_offset)
            .unwrap_or(input.current_offset);
        let geometry = state
            .Layout()
            .borrow()
            .Pointer().PointerScrollbarTargetThumbGeometry(scrollbar, target);
        geometry
    }
    fn StartScrollbarTimer(
        &self,
        delay: std::time::Duration,
        task: ScrollbarTimerTask,
    ) -> io::Result<u64> {
        let state = PointerState(self);
        let document = state.page.main.document.borrow().GetDocument().RootHandle();
        Ok(state
            .page
            .popup_tasks
            .Post(document, delay.as_secs_f64(), TimerTask(self, task))
            .0)
    }
    fn CancelScrollbarTimer(&self, token: u64) {
        if let Some(page) = self.frame.upgrade().and_then(|frame| frame.Page()) {
            page
                .popup_tasks
                .Cancel(dom_values::popup_types::PopupTaskId(token));
        }
    }
    fn ScrollbarPointFromRootFrame(
        &self,
        owner: &Persistent<Scrollbar>,
        point: gfx::Point,
    ) -> gfx::Point {
        let state = PointerState(self);
        // Each Page is its own local root. FrameView conversion is identity;
        // the resident scrollbar owner then performs its box-local conversion.
        let point = state.Layout().borrow().Pointer().PointerScrollbarPointFromRootFrame(
            unsafe { &*owner.Get() },
            state.PointFromRoot(point),
        );
        point
    }
    fn InputEventsScaleFactor(&self) -> f32 {
        // LocalFrameView::InputEventsScaleFactor, cc:2082-2085: the
        // current Page has an inactive VisualViewport (scale 1) and no device
        // emulation transform. CSS/layout zoom is deliberately not this scale.
        1.0
    }
    fn CountScrollbarUse(&self, feature: ScrollbarThumbUse) {
        use dom::use_counter::WebFeature;
        let feature = match feature {
            ScrollbarThumbUse::VerticalMouse => {
                WebFeature::kVerticalScrollbarThumbScrollingWithMouse
            }
            ScrollbarThumbUse::VerticalTouch => {
                WebFeature::kVerticalScrollbarThumbScrollingWithTouch
            }
            ScrollbarThumbUse::HorizontalMouse => {
                WebFeature::kHorizontalScrollbarThumbScrollingWithMouse
            }
            ScrollbarThumbUse::HorizontalTouch => {
                WebFeature::kHorizontalScrollbarThumbScrollingWithTouch
            }
            ScrollbarThumbUse::ReversedButtonDirection => {
                WebFeature::kScrollbarUseScrollbarButtonReversedDirection
            }
            ScrollbarThumbUse::VerticalButton => WebFeature::kScrollbarUseVerticalScrollbarButton,
            ScrollbarThumbUse::HorizontalButton => {
                WebFeature::kScrollbarUseHorizontalScrollbarButton
            }
            ScrollbarThumbUse::VerticalTrack => WebFeature::kScrollbarUseVerticalScrollbarTrack,
            ScrollbarThumbUse::HorizontalTrack => WebFeature::kScrollbarUseHorizontalScrollbarTrack,
        };
        PointerState(self)
            .Document()
            .borrow()
            .GetDocument()
            .CountUse(feature);
    }
    fn InjectScrollbarGesture(&self, request: ScrollbarGesture) -> io::Result<()> {
        PointerState(self).page.InjectScrollbarGesture(request)
    }
    fn ResizeAreaForNode(&self, node: u64) -> Option<NativePointerResizeArea> {
        let state = PointerState(self);
        state.EnsureLayoutOutput();
        let area = state.Layout().borrow().Pointer().PointerResizeAreaForNode(node);
        area
    }
    fn IsAbsolutePointInResizeControl(
        &self,
        area: &NativePointerResizeArea,
        point: gfx::Point,
    ) -> bool {
        let state = PointerState(self);
        let contains = state
            .Layout()
            .borrow()
            .Pointer().PointerResizeAreaContainsTouchPoint(area, state.PointFromRoot(point));
        contains
    }
    fn SetInResizeMode(&self, area: &NativePointerResizeArea, value: bool) {
        let state = PointerState(self);
        state.Layout().borrow_mut().Apply(state.Document().borrow().GetDocument(), LayoutMutation::Pointer(
            PointerMutation::SetResizeAreaInResizeMode { area, value },
        ));
    }
    fn InResizeMode(&self, area: &NativePointerResizeArea) -> bool {
        PointerState(self)
            .Layout()
            .borrow()
            .Pointer().PointerResizeAreaInResizeMode(area)
    }
    fn HasLayerAndLayoutBox(&self, area: &NativePointerResizeArea) -> bool {
        PointerState(self)
            .Layout()
            .borrow()
            .Pointer().PointerResizeAreaHasLayerAndLayoutBox(area)
    }
    fn InitializeResizeTransform(
        &self,
        area: &NativePointerResizeArea,
        point: gfx::Point,
    ) -> gfx::Transform {
        let state = PointerState(self);
        let transform = state
            .Layout()
            .borrow()
            .Pointer().InitializePointerResizeTransform(area, state.PointFromRoot(point));
        transform
    }
    fn Resize(
        &self,
        area: &NativePointerResizeArea,
        point: gfx::Point,
        transform: &gfx::Transform,
    ) -> io::Result<()> {
        let state = PointerState(self);
        let plan =
            state
                .Layout()
                .borrow()
                .Pointer().PlanPointerResize(area, state.PointFromRoot(point), transform);
        let Some(plan) = plan else {
            return Ok(());
        };
        // Source Element::SetInlineStyleProperty owns declaration mutation.
        // Native Layout supplies only typed pixel values, never CSS text.
        for (property, value) in [
            (style_values::CSSPropertyID::kWidth, plan.width_px),
            (style_values::CSSPropertyID::kHeight, plan.height_px),
        ] {
            let Some(value) = value else {
                continue;
            };
            let result = {
                let owner = state.Document().borrow();
                let document = owner.GetDocument();
                let index = document.FindNodeById(plan.node_id).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::NotFound, "resize element detached")
                })?;
                let value = style::css_values::numeric(
                    value as f64,
                    style::css_primitive_value::UnitType::kPixels,
                );
                style::SetInlineCSSPropertyValue(
                    &document.Node(index).InlineStyle(),
                    property,
                    value,
                    document.GetCompatibilityMode()
                        == dom::persistent_document::CompatibilityMode::kNoQuirks,
                )
            };
            let (inline_style, independent) = match result {
                style::CSSInlineDeclarationMutation::Changed(value) => (value, false),
                style::CSSInlineDeclarationMutation::ChangedIndependent(value) => (value, true),
                style::CSSInlineDeclarationMutation::Unchanged => continue,
            };
            state.ApplyDOMMutation(dom::dom_mutation::DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: plan.node_id,
                name: "style".into(),
                value: inline_style.SourceText().to_owned(),
                inline_style: Some(inline_style),
                inline_style_independent: independent,
                ..Default::default()
            });
        }
        // Source cc:2513 Document::UpdateStyleAndLayout(kSizeChange). All
        // Layout borrows above ended before publishing DOM changes or flushing.
        state.EnsureLayoutOutput();
        Ok(())
    }
}

/// The original per-Document owners, borrowed through one pointer-control
/// provider. Shared host timing/task services stay on the containing Page.
struct PointerFrameState {
    /// The frame's Page (Frame::GetPage): task runner, timing, compositor.
    page: Rc<PageState>,
    /// The frame's Document and per-document engines.
    doc: Rc<FrameDocument>,
    /// The frame's identity in the frame tree.
    identity: u64,
    /// The child frame's owners; None for the main frame.
    child: Option<(
        Rc<super::local_frame::LocalFrame>,
        Rc<FrameDocument>,
    )>,
}
impl PointerFrameState {
    fn Layout(&self) -> &RefCell<layout::LayoutEngine> {
        &self.doc.layout
    }
    fn Document(&self) -> &Rc<DocumentEngine> {
        &self.doc.document
    }
    /// LocalFrameView::ConvertFromRootFrame for the frame's view (identity
    /// for the main frame).
    fn PointFromRoot(&self, point: gfx::Point) -> gfx::Point {
        self.page
            .FrameTree()
            .RootPointToFrame(self.identity, point)
            .expect("prepared embedded owner coordinates")
    }
    fn EnsureLayoutOutput(&self) {
        self.page.EnsureFrameLayout(self.identity);
    }
    // The main frame's DOM mutations go through the Page's mutation path
    // (mutation observers, animation paint batch); a child's apply on its
    // DocumentEngine and dirty the frame tree.
    fn ApplyDOMMutation(&self, mutation: dom::dom_mutation::DOMMutation) {
        if let Some((frame, runtime)) = &self.child {
            runtime
                .document
                .ApplyDOMMutation(&mutation)
                .unwrap_or_else(|error| std::panic::panic_any(error));
            frame.MarkNavigationDirty();
        } else {
            self.page.ApplyDOMMutationWithoutScript(&mutation);
        }
    }
    fn InvalidatePaintForNode(&self, node: u64) {
        if self.Document().borrow_mut().InvalidatePaintForNode(node) {
            if let Some((frame, _)) = &self.child {
                frame.MarkNavigationDirty();
            } else {
                self.page.ScheduleFrame();
            }
        }
    }
}
