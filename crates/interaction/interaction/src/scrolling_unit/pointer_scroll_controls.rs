//! PointerManager leaves over canonical Scrollbar/ScrollableArea owners.
//! Scrollbar algorithms stay in InteractionScroll; Layout owns resize used
//! values and geometry. Page supplies only scoped native calls and effects.
use crate::core::input::pointer_event_manager::{
    PointerResizeArea, PointerResizeTransform,
};
use foundation::{ Persistent};
use interaction_input::public::common::input::{
    web_gesture_event::WebGestureEvent, web_input_event::Type, web_mouse_event::WebMouseEvent,
    web_pointer_event::WebPointerEvent,
};
use interaction_scrolling::core::scroll::scrollbar::{
    self, ScrollOffsets, ScrollbarGesture, ScrollbarSource,
    ScrollbarThumbUse, ThumbGeometry,
};
use interaction_scrolling::core::scroll::{scrollbar_animation as animation, scrollbar_theme};
use layout::{
    queries::NativePointerResizeArea,
    object::Scrollbar,
    values::{ScrollbarOrientation, ScrollbarPart},
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    io,
    rc::{Rc, Weak},
    time::Duration,
};

use crate::frame_host::{
    FrameClients, FrameHostBinding, FrameTask, FrameTaskHandle, FrameTaskType, FrameView,
    LifecycleTarget,
};
#[derive(Clone, Copy)]
pub struct ScrollbarTimerTask {
    pub scrollbar_identity: usize,
    pub generation: u64,
    pub kind: ScrollbarTimerKind,
}
#[derive(Clone, Copy)]
pub enum ScrollbarTimerKind {
    Autoscroll,
    Mac(animation::Timer),
    OverlayFade,
}
/// The composited scrollbar layer values a Mac overlay-scrollbar animation
/// step published (ScrollbarAnimatorMac -> Scrollbar::SetNeedsPaintInvalidation
/// -> ScrollableArea::SetScrollbarNeedsPaintInvalidation, scrollable_area.cc),
/// computed by Layout on the frame's view.
#[derive(Clone, Copy, Debug)]
pub struct ScrollbarPaintInvalidation {
    /// The scrollbar's cc layer element.
    pub compositor_element_id: foundation::CompositorElementId,
    /// The scrollable area's node, repainted when visibility changed.
    pub target_node_id: u64,
    pub painted_opacity: f32,
    pub painted_thumb_width: i32,
    pub needs_repaint: bool,
    pub hidden_changed: bool,
}
/// The scrollbar paint invalidation whose routing the Page owns: the
/// composited scrollbar layer (cc PaintedScrollbarLayer, pushed through the
/// Page's Layerize) takes the values, or the Page runs the targeted paint
/// invalidation of the owning frame. Every read, the overlay-fade timers,
/// the resize's inline-style mutation and Layout's mutations are this
/// unit's (FrameView, FrameScheduler, FrameHost::ApplyLayout).
// Kept: embedder service (the composited scrollbar layer lives in the Page's
// Layerize / compositor, scrollable_area.cc SetScrollbarNeedsPaintInvalidation;
// implemented in browser).
pub trait PagePointerScrollControls {
    fn SetScrollbarNeedsPaintInvalidation(&self, update: ScrollbarPaintInvalidation);
}

/// ScrollableArea::fade_overlay_scrollbars_timer_: one pending overlay fade
/// per scrollable area, keyed by the area's identity.
struct OverlayFadeTimer {
    generation: u64,
    token: u64,
    area: NativePointerResizeArea,
}

/// The frame's own side of its scrollbar and resizer controls: the reads
/// Blink's Scrollbar / PaintLayerScrollableArea make on the frame's
/// LocalFrameView and EventHandler (computed from the frame's FrameView and
/// MouseEventManager), Layout's resize-mode door, and the frame's
/// FrameScheduler (clock, timers, visual updates, scrollbar gesture
/// injection). Holds the frame's units weakly: they own these controls.
pub(crate) struct FrameScrollbarServices {
    units: Weak<crate::frame::FrameUnits>,
    /// The pending overlay fades of the frame's scrollable areas.
    overlay_timers: RefCell<HashMap<usize, OverlayFadeTimer>>,
    overlay_generation: Cell<u64>,
}
impl FrameScrollbarServices {
    pub(crate) fn new(units: Weak<crate::frame::FrameUnits>) -> Rc<Self> {
        Rc::new(Self {
            units,
            overlay_timers: Default::default(),
            overlay_generation: Cell::new(0),
        })
    }
    fn Host(&self) -> Option<FrameHostBinding> {
        self.units.upgrade()?.frame_host.borrow().clone()
    }
    fn Clients(&self) -> Option<FrameClients> {
        self.units.upgrade()?.frame_clients.borrow().clone()
    }
    /// The frame's view for one read; None while the frame has no view to
    /// lend (detached, or an owner is borrowed up the stack).
    fn ReadView<T>(&self, read: impl FnOnce(&FrameView<'_>) -> T) -> Option<T> {
        self.Host()?.ReadView(read).ok()
    }
    /// LocalFrameView::ConvertFromRootFrame for the frame's view (identity
    /// for the main frame), rounded to the nearest point.
    fn PointFromRoot(view: &FrameView<'_>, point: gfx::Point) -> gfx::Point {
        let point = view
            .ConvertFromRootFrame(gfx::PointF::new(point.x() as f32, point.y() as f32))
            .expect("prepared embedded owner coordinates");
        gfx::Point::new(point.x().round() as i32, point.y().round() as i32)
    }
    /// Scrollbar::MouseInFrameRect / ScrollableArea::MouseIsOverScrollbar:
    /// the frame's MouseEventManager's last root-frame position in the
    /// scrollbar's frame rect.
    fn MouseInScrollbarFrameRect(&self, owner: &Persistent<Scrollbar>) -> bool {
        let Some(units) = self.units.upgrade() else {
            return false;
        };
        let point = units
            .event_handling
            .source_input
            .mouse
            .LastKnownMousePositionInRootFrame();
        let point = gfx::Point::new(point.x().floor() as i32, point.y().floor() as i32);
        self.ReadView(|view| {
            let point = Self::PointFromRoot(view, point);
            let bar = unsafe { &*owner.Get() };
            bar.IsConnectedToScrollableArea() && bar.FrameRect().ContainsPoint(point)
        })
        .unwrap_or(false)
    }
    /// The monotonic clock ScrollbarTheme animations read (FrameScheduler).
    fn MonotonicTimeMicros(&self) -> i64 {
        self.Clients()
            .map_or(0, |clients| clients.scheduler.MonotonicTimeMicros())
    }
    /// Scrollbar::SetNeedsPaintInvalidation's
    /// PaintArtifactCompositor::SetNeedsUpdate: LocalFrameView::
    /// ScheduleAnimation (FrameScheduler::ScheduleVisualUpdate).
    fn ScrollbarPaintArtifactCompositorNeedsUpdate(&self) {
        if let (Some(host), Some(clients)) = (self.Host(), self.Clients()) {
            clients.scheduler.ScheduleVisualUpdate(host.frame);
        }
    }
    /// The thumb geometry at the ScrollAnimator's desired target offset
    /// (scrollbar.cc), with the frame's user ScrollAnimators.
    fn TargetThumbGeometry(&self, owner: &Persistent<Scrollbar>) -> (i32, i32) {
        let scrollbar = unsafe { &*owner.Get() };
        let input = scrollbar
            .InputScrollState()
            .expect("connected source scrollbar");
        let animators = self.units.upgrade().and_then(|units| {
            units
                .scrolling
                .native_scroll
                .borrow()
                .as_ref()
                .map(|owners| owners.Animators().clone())
        });
        let target = animators
            .and_then(|animators| animators.Get(input.area_identity))
            .and_then(|animator| animator.Snapshot().desired_target_offset)
            .unwrap_or(input.current_offset);
        self.ReadView(|view| {
            view.layout
                .Pointer()
                .PointerScrollbarTargetThumbGeometry(scrollbar, target)
        })
        .unwrap_or_else(|| {
            let geometry = scrollbar.ThemeGeometryAt(scrollbar.CurrentPos());
            (geometry.thumb_position, geometry.thumb_length)
        })
    }
    /// One of the Scrollbar's timers, on the frame's task runner.
    fn StartScrollbarTimer(&self, delay: Duration, task: ScrollbarTimerTask) -> io::Result<u64> {
        let (Some(host), Some(clients)) = (self.Host(), self.Clients()) else {
            return Err(io::Error::other("scrollbar timer: the frame has no FrameScheduler"));
        };
        clients
            .scheduler
            .PostTask(
                host.frame,
                FrameTaskType::InternalDefault,
                FrameTask::ScrollbarTimer(task),
                delay,
            )
            .map(|handle| handle.0)
    }
    fn CancelScrollbarTimer(&self, token: u64) {
        if let (Some(host), Some(clients)) = (self.Host(), self.Clients()) {
            clients.scheduler.CancelTask(host.frame, FrameTaskHandle(token));
        }
    }
    /// Scrollbar::ConvertFromRootFrame: the frame view's conversion, then
    /// the resident scrollbar's box-local conversion.
    fn ScrollbarPointFromRootFrame(&self, owner: &Persistent<Scrollbar>, point: gfx::Point) -> gfx::Point {
        self.ReadView(|view| {
            let point = Self::PointFromRoot(view, point);
            view.layout
                .Pointer()
                .PointerScrollbarPointFromRootFrame(unsafe { &*owner.Get() }, point)
        })
        .unwrap_or(point)
    }
    /// LocalFrameView::InputEventsScaleFactor (local_frame_view.cc:2082-2085):
    /// the Page has an inactive VisualViewport (scale 1) and no device
    /// emulation transform. CSS/layout zoom is deliberately not this scale.
    fn InputEventsScaleFactor(&self) -> f32 {
        1.0
    }
    /// Document::CountUse (UseCounter) on the frame's Document.
    fn CountScrollbarUse(&self, feature: ScrollbarThumbUse) {
        use dom::use_counter::WebFeature;
        let feature = match feature {
            ScrollbarThumbUse::VerticalMouse => WebFeature::kVerticalScrollbarThumbScrollingWithMouse,
            ScrollbarThumbUse::VerticalTouch => WebFeature::kVerticalScrollbarThumbScrollingWithTouch,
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
            ScrollbarThumbUse::HorizontalButton => WebFeature::kScrollbarUseHorizontalScrollbarButton,
            ScrollbarThumbUse::VerticalTrack => WebFeature::kScrollbarUseVerticalScrollbarTrack,
            ScrollbarThumbUse::HorizontalTrack => WebFeature::kScrollbarUseHorizontalScrollbarTrack,
        };
        self.ReadView(|view| view.dom.GetDocument().CountUse(feature));
    }
    /// InputHandlerProxy scrollbar gesture injection (WidgetInputHandlerManager).
    fn InjectScrollbarGesture(&self, request: ScrollbarGesture) -> io::Result<()> {
        let Some(clients) = self.Clients() else {
            return Err(io::Error::other("scrollbar gesture: the frame has no FrameScheduler"));
        };
        clients.scheduler.PostInputToImpl(request)
    }
    /// ScrollableArea::MouseEnteredScrollbar / MouseExitedScrollbar /
    /// ShowNonMacOverlayScrollbars (scrollable_area.cc:682-715,961-1002):
    /// Layout decides the overlay visibility on the live area; this frame
    /// keeps its fade timer (FrameScheduler) and schedules the repaint.
    fn ScrollbarInteraction(
        &self,
        owner: &Persistent<Scrollbar>,
        event: layout::values::NativeScrollbarInteraction,
    ) -> io::Result<()> {
        // A Browser Page is an ordinary LocalFrame, including browser chrome.
        // It is not Blink's separate PagePopup widget.
        let update = self
            .ReadView(|view| {
                view.layout
                    .Pointer()
                    .PointerScrollbarInteraction(unsafe { &*owner.Get() }, event, false)
            })
            .flatten();
        let Some((area, update)) = update else {
            return Ok(());
        };
        let identity = area.Identity();
        if update.stop_timer || update.schedule_after_us.is_some() {
            let timer = self.overlay_timers.borrow_mut().remove(&identity);
            if let Some(timer) = timer {
                self.CancelScrollbarTimer(timer.token);
            }
        }
        if let Some(delay) = update.schedule_after_us {
            let generation = self
                .overlay_generation
                .get()
                .checked_add(1)
                .expect("overlay timer generation");
            self.overlay_generation.set(generation);
            let token = self.StartScrollbarTimer(
                Duration::from_micros(delay),
                ScrollbarTimerTask {
                    scrollbar_identity: identity,
                    generation,
                    kind: ScrollbarTimerKind::OverlayFade,
                },
            )?;
            self.overlay_timers.borrow_mut().insert(
                identity,
                OverlayFadeTimer {
                    generation,
                    token,
                    area,
                },
            );
        }
        self.ScrollbarPaintArtifactCompositorNeedsUpdate();
        Ok(())
    }
    /// ScrollableArea::FadeOverlayScrollbarsTimerFired, only for the fade
    /// this task was posted for (a newer one replaced it), through Layout's
    /// door.
    fn RunOverlayFadeTimer(&self, task: ScrollbarTimerTask) {
        let timer = {
            let mut timers = self.overlay_timers.borrow_mut();
            if !timers
                .get(&task.scrollbar_identity)
                .is_some_and(|timer| timer.generation == task.generation)
            {
                return;
            }
            timers
                .remove(&task.scrollbar_identity)
                .expect("live overlay task")
        };
        let Some(host) = self.Host() else {
            return;
        };
        host.host.ApplyLayout(
            host.frame,
            layout::mutation::LayoutMutation::Pointer(
                layout::mutation::PointerMutation::ScrollbarFadeTimerFired(&timer.area),
            ),
        );
        self.ScrollbarPaintArtifactCompositorNeedsUpdate();
    }
    /// The frame's pending overlay fades end with its Document.
    fn CancelOverlayTimers(&self) {
        let timers: Vec<_> = self.overlay_timers.borrow_mut().drain().collect();
        for (_, timer) in timers {
            self.CancelScrollbarTimer(timer.token);
        }
    }
    /// The Mac overlay-scrollbar animation step on the live scrollbar
    /// (ScrollbarAnimatorMac): Layout stores the painted values; the
    /// composited layer's update leaves through the Page.
    fn PublishMacScrollbarAnimation(
        &self,
        controls: &dyn PagePointerScrollControls,
        owner: &Persistent<Scrollbar>,
        values: (f32, f32, i32, bool, bool, Option<bool>),
    ) {
        let (thumb, track, width, thumb_dirty, track_dirty, hidden) = values;
        let update = self
            .ReadView(|view| {
                view.layout.Pointer().PublishPointerMacScrollbarAnimation(
                    unsafe { &*owner.Get() },
                    thumb,
                    track,
                    width,
                    thumb_dirty,
                    track_dirty,
                    hidden,
                )
            })
            .flatten();
        if let Some(update) = update {
            controls.SetScrollbarNeedsPaintInvalidation(ScrollbarPaintInvalidation {
                compositor_element_id: update.compositor_element_id,
                target_node_id: update.target_node_id,
                painted_opacity: update.painted_opacity,
                painted_thumb_width: update.painted_thumb_width,
                needs_repaint: update.needs_repaint,
                hidden_changed: update.hidden_changed,
            });
        }
    }
    /// PaintLayerScrollableArea::Resize (paint_layer_scrollable_area.cc
    /// 2470-2515): Layout plans the new size; Element::SetInlineStyleProperty
    /// writes each changed dimension on the frame's Document (one mutation at
    /// a time, each over the declaration the previous one left), then
    /// Document::UpdateStyleAndLayout(kSizeChange).
    fn Resize(
        &self,
        area: &NativePointerResizeArea,
        point: gfx::Point,
        transform: &gfx::Transform,
    ) -> io::Result<()> {
        let detached = || io::Error::other("pointer resize: the frame has no view");
        let host = self.Host().ok_or_else(detached)?;
        let plan = host
            .ReadView(|view| {
                let point = Self::PointFromRoot(view, point);
                view.layout.Pointer().PlanPointerResize(area, point, transform)
            })
            .map_err(|_| detached())?;
        let Some(plan) = plan else {
            return Ok(());
        };
        for (property, value) in [
            (style_values::CSSPropertyID::kWidth, plan.width_px),
            (style_values::CSSPropertyID::kHeight, plan.height_px),
        ] {
            let Some(value) = value else {
                continue;
            };
            // Source Element::SetInlineStyleProperty owns the declaration
            // mutation; Layout supplies only typed pixel values.
            let result = host
                .ReadView(|view| {
                    let document = view.dom.GetDocument();
                    let index = document.FindNodeById(plan.node_id).ok_or_else(|| {
                        io::Error::new(io::ErrorKind::NotFound, "resize element detached")
                    })?;
                    let value = style::css_values::numeric(
                        value as f64,
                        style::css_primitive_value::UnitType::kPixels,
                    );
                    Ok::<_, io::Error>(style::SetInlineCSSPropertyValue(
                        &document.Node(index).InlineStyle(),
                        property,
                        value,
                        document.GetCompatibilityMode()
                            == dom::persistent_document::CompatibilityMode::kNoQuirks,
                    ))
                })
                .map_err(|_| detached())??;
            let (inline_style, independent) = match result {
                style::CSSInlineDeclarationMutation::Changed(value) => (value, false),
                style::CSSInlineDeclarationMutation::ChangedIndependent(value) => (value, true),
                style::CSSInlineDeclarationMutation::Unchanged => continue,
            };
            // The frame's DOM mutation leaves synchronously through its
            // emitter (the Page's mutation path for the frame's Document).
            let units = self.units.upgrade().ok_or_else(detached)?;
            (units.emit)(crate::interaction_contract::InteractionOutput::DocumentMutation(
                dom::dom_mutation::DOMMutation {
                    mutation_type: dom::dom_mutation::DOMMutationType::kSetAttribute,
                    target_node_id: plan.node_id,
                    name: "style".into(),
                    value: inline_style.SourceText().to_owned(),
                    inline_style: Some(inline_style),
                    inline_style_independent: independent,
                    ..Default::default()
                },
            ));
        }
        // paint_layer_scrollable_area.cc:2513 Document::UpdateStyleAndLayout
        // (kSizeChange), after every view above is closed.
        host.UpdateLifecycle(LifecycleTarget::StyleAndLayout)
            .map_err(|error| io::Error::other(format!("pointer resize lifecycle: {error:?}")))
    }
    /// The enclosing PaintLayerScrollableArea of `node` after
    /// Document::UpdateStyleAndLayout.
    fn ResizeAreaForNode(&self, node: u64) -> Option<NativePointerResizeArea> {
        let host = self.Host()?;
        let _ = host.UpdateLifecycle(LifecycleTarget::StyleAndLayout);
        host.ReadView(|view| view.layout.Pointer().PointerResizeAreaForNode(node))
            .ok()
            .flatten()
    }
    fn IsAbsolutePointInResizeControl(&self, area: &NativePointerResizeArea, point: gfx::Point) -> bool {
        self.ReadView(|view| {
            let point = Self::PointFromRoot(view, point);
            view.layout
                .Pointer()
                .PointerResizeAreaContainsTouchPoint(area, point)
        })
        .unwrap_or(false)
    }
    /// PaintLayerScrollableArea::SetInResizeMode, through Layout's door.
    fn SetInResizeMode(&self, area: &NativePointerResizeArea, value: bool) {
        if let Some(host) = self.Host() {
            host.host.ApplyLayout(
                host.frame,
                layout::mutation::LayoutMutation::Pointer(
                    layout::mutation::PointerMutation::SetResizeAreaInResizeMode { area, value },
                ),
            );
        }
    }
    fn InResizeMode(&self, area: &NativePointerResizeArea) -> bool {
        self.ReadView(|view| view.layout.Pointer().PointerResizeAreaInResizeMode(area))
            .unwrap_or(false)
    }
    fn HasLayerAndLayoutBox(&self, area: &NativePointerResizeArea) -> bool {
        self.ReadView(|view| view.layout.Pointer().PointerResizeAreaHasLayerAndLayoutBox(area))
            .unwrap_or(false)
    }
    fn InitializeResizeTransform(&self, area: &NativePointerResizeArea, point: gfx::Point) -> gfx::Transform {
        self.ReadView(|view| {
            let point = Self::PointFromRoot(view, point);
            view.layout
                .Pointer()
                .InitializePointerResizeTransform(area, point)
        })
        .unwrap_or_default()
    }
}

/// Strong retention represents the original native object's wrapper identity.
/// PointerManager's capture members are Weak; per-hit wrappers would otherwise
/// expire between down and move. Clear this registry at source Clear/dispose.
pub struct PagePointerScrollControlOwners {
    controls: Rc<dyn PagePointerScrollControls>,
    frame: Rc<FrameScrollbarServices>,
    scrollbars: RefCell<HashMap<usize, Rc<NativePointerScrollbar>>>,
    areas: RefCell<HashMap<usize, Rc<NativePointerResizeOwner>>>,
}
impl PagePointerScrollControlOwners {
    pub(crate) fn new(
        controls: Rc<dyn PagePointerScrollControls>,
        frame: Rc<FrameScrollbarServices>,
    ) -> Self {
        Self {
            controls,
            frame,
            scrollbars: Default::default(),
            areas: Default::default(),
        }
    }
    pub fn Clear(&self) {
        for scrollbar in self.scrollbars.borrow().values() {
            scrollbar::StopTimerIfNeeded(scrollbar.as_ref());
            for (_, (_, token)) in scrollbar.mac_tokens.borrow_mut().drain() {
                self.frame.CancelScrollbarTimer(token);
            }
        }
        self.frame.CancelOverlayTimers();
        self.scrollbars.borrow_mut().clear();
        self.areas.borrow_mut().clear();
    }
    pub fn Scrollbar(&self, owner: Persistent<Scrollbar>) -> Rc<dyn crate::core::input::event_handler::Scrollbar> {
        self.NativeScrollbar(owner)
    }
    fn NativeScrollbar(&self, owner: Persistent<Scrollbar>) -> Rc<NativePointerScrollbar> {
        self.scrollbars
            .borrow_mut()
            .entry(owner.Get() as usize)
            .or_insert_with(|| {
                Rc::new(NativePointerScrollbar {
                    owner,
                    controls: self.controls.clone(),
                    frame: self.frame.clone(),
                    error: RefCell::new(None),
                    timer_token: Cell::new(None),
                    mac_animation: RefCell::new(None),
                    mac_tokens: RefCell::new(HashMap::new()),
                })
            })
            .clone()
    }
    pub fn HandleGestureTapOrPress(
        &self,
        owner: Persistent<Scrollbar>,
        event: &WebGestureEvent,
    ) -> io::Result<bool> {
        let owner = self.NativeScrollbar(owner);
        let handled = scrollbar::HandleGestureTapOrPress(owner.as_ref(), event);
        let error = owner.error.borrow_mut().take();
        match error {
            Some(error) => Err(error),
            None => Ok(handled),
        }
    }
    pub fn EventHandlerScrollbar(
        &self,
        owner: Persistent<Scrollbar>,
    ) -> Rc<dyn crate::core::input::event_handler::Scrollbar> {
        self.NativeScrollbar(owner)
    }
    /// Captured EventHandler results reuse the original overflow-control owner;
    /// converting back must never manufacture a different Scrollbar identity.
    pub(crate) fn HitTestScrollbar(
        &self,
        scrollbar: &Rc<dyn crate::core::input::event_handler::Scrollbar>,
    ) -> Option<interaction_hit_testing::core::layout::hit_test_result::ScrollbarRef> {
        let native = self.scrollbars.borrow().values().find_map(|native| {
            let candidate: Rc<dyn crate::core::input::event_handler::Scrollbar> =
                native.clone();
            Rc::ptr_eq(&candidate, scrollbar).then(|| native.owner.clone())
        })?;
        Some(Rc::new(
            interaction_hit_testing::core::layout::hit_test_result::Scrollbar::new(native),
        ))
    }
    pub fn HandleNativeActivities(
        &self,
        activities: Vec<
            layout::values::NativeScrollbarActivity,
        >,
    ) -> io::Result<()> {
        use layout::values::NativeScrollbarActivityKind as Kind;
        for activity in activities {
            let owner = self.NativeScrollbar(activity.scrollbar);
            if matches!(activity.kind, Kind::Removed) {
                for (_, (_, token)) in owner.mac_tokens.borrow_mut().drain() {
                    self.frame.CancelScrollbarTimer(token);
                }
                owner.mac_animation.borrow_mut().take();
                continue;
            }
            if !owner.native().IsOverlayScrollbar() {
                continue;
            }
            if owner.mac_animation.borrow().is_none() {
                let (expanded, unexpanded) = match owner.native().CSSScrollbarWidth() {
                    style_values::EScrollbarWidth::kNone => (0, 0),
                    style_values::EScrollbarWidth::kThin => (14, 10),
                    _ => (16, 12),
                };
                *owner.mac_animation.borrow_mut() = Some(animation::MacScrollbarAnimation::new(expanded, unexpanded, foundation::scrollbar_theme_settings::ScrollbarThemeSettings::ScrollbarAnimationsEnabled()));
            }
            let activity = match activity.kind {
                Kind::Added | Kind::Removed => continue,
                Kind::Scrolled => animation::Activity::Scrolled(
                    self.frame.MouseInScrollbarFrameRect(&owner.owner),
                ),
                Kind::FadeInDeferred => animation::Activity::FadeInDeferred(
                    self.frame.MouseInScrollbarFrameRect(&owner.owner),
                ),
                Kind::FadeOutIfNeeded => animation::Activity::FadeOutIfNeeded,
                Kind::MouseEntered => animation::Activity::Entered,
                Kind::MouseExited => animation::Activity::Exited,
            };
            let now = animation::TimeTicks::FromMicroseconds(self.frame.MonotonicTimeMicros());
            let effects = owner
                .mac_animation
                .borrow_mut()
                .as_mut()
                .expect("registered Mac animator")
                .Activity(activity, now);
            owner.ApplyMacEffects(effects)?;
        }
        Ok(())
    }
    pub fn RunTimer(&self, task: ScrollbarTimerTask) -> io::Result<()> {
        match task.kind {
            ScrollbarTimerKind::Autoscroll => self.RunAutoscrollTimer(task),
            ScrollbarTimerKind::OverlayFade => {
                self.frame.RunOverlayFadeTimer(task);
                Ok(())
            }
            ScrollbarTimerKind::Mac(timer) => {
                let Some(owner) = self
                    .scrollbars
                    .borrow()
                    .get(&task.scrollbar_identity)
                    .cloned()
                else {
                    return Ok(());
                };
                if !owner
                    .mac_tokens
                    .borrow()
                    .get(&timer)
                    .is_some_and(|(generation, _)| *generation == task.generation)
                {
                    return Ok(());
                }
                owner.mac_tokens.borrow_mut().remove(&timer);
                let now =
                    animation::TimeTicks::FromMicroseconds(self.frame.MonotonicTimeMicros());
                let effects = owner
                    .mac_animation
                    .borrow_mut()
                    .as_mut()
                    .map(|animation| animation.TimerFired(timer, task.generation, now))
                    .unwrap_or_default();
                owner.ApplyMacEffects(effects)
            }
        }
    }
    pub fn RunAutoscrollTimer(&self, task: ScrollbarTimerTask) -> io::Result<()> {
        let Some(owner) = self
            .scrollbars
            .borrow()
            .get(&task.scrollbar_identity)
            .cloned()
        else {
            return Ok(());
        };
        let state = owner.native().InputState();
        if !state.autoscroll_timer_active.get()
            || state.autoscroll_timer_generation.get() != task.generation
        {
            return Ok(());
        }
        state.autoscroll_timer_active.set(false);
        owner.timer_token.set(None);
        scrollbar::AutoscrollTimerFired(owner.as_ref());
        let error = owner.error.borrow_mut().take();
        error.map_or(Ok(()), Err)
    }
    pub fn AutoscrollPressedPart(
        &self,
        owner: Persistent<Scrollbar>,
        delay: Duration,
    ) -> io::Result<()> {
        let owner = self.NativeScrollbar(owner);
        scrollbar::AutoscrollPressedPart(owner.as_ref(), delay);
        let error = owner.error.borrow_mut().take();
        error.map_or(Ok(()), Err)
    }
    pub fn AutoscrollPressedPartWithInitialDelay(
        &self,
        owner: Persistent<Scrollbar>,
    ) -> io::Result<()> {
        let native = unsafe { &*owner.Get() };
        let delay = if !native.IsCustomScrollbar()
            && native.ThemeMetrics().uses_macos_painted_scrollbars
        {
            foundation::scrollbar_theme_settings::ScrollbarThemeSettings::MacInitialAutoscrollTimerDelay()
        } else {
            Duration::from_millis(250)
        };
        self.AutoscrollPressedPart(owner, delay)
    }
    pub fn StopAutoscrollTimer(&self, owner: Persistent<Scrollbar>) {
        let owner = self.NativeScrollbar(owner);
        scrollbar::StopTimerIfNeeded(owner.as_ref());
    }
    pub fn EnclosingLayerScrollableArea(&self, node: u64) -> Option<Rc<dyn PointerResizeArea>> {
        let area = self.frame.ResizeAreaForNode(node)?;
        Some(
            self.areas
                .borrow_mut()
                .entry(area.Identity())
                .or_insert_with(|| {
                    Rc::new(NativePointerResizeOwner {
                        area,
                        frame: self.frame.clone(),
                    })
                })
                .clone(),
        )
    }
}
struct NativePointerScrollbar {
    owner: Persistent<Scrollbar>,
    controls: Rc<dyn PagePointerScrollControls>,
    frame: Rc<FrameScrollbarServices>,
    error: RefCell<Option<io::Error>>,
    timer_token: Cell<Option<u64>>,
    mac_animation: RefCell<Option<animation::MacScrollbarAnimation>>,
    mac_tokens: RefCell<HashMap<animation::Timer, (u64, u64)>>,
}
impl NativePointerScrollbar {
    fn MouseTheme(&self) -> scrollbar_theme::MouseTheme {
        if self.native().IsCustomScrollbar() {
            scrollbar_theme::MouseTheme::Base
        } else if self.native().ThemeMetrics().uses_macos_painted_scrollbars {
            scrollbar_theme::MouseTheme::Mac
        } else if !self.native().IsOverlayScrollbar()
            || foundation::scrollbar_theme_settings::ScrollbarThemeSettings::FluentScrollbarsEnabled(
            )
        {
            scrollbar_theme::MouseTheme::Aura
        } else {
            scrollbar_theme::MouseTheme::Base
        }
    }
    fn Interaction(
        &self,
        event: layout::values::NativeScrollbarInteraction,
    ) {
        if let Err(error) = self.frame.ScrollbarInteraction(&self.owner, event) {
            self.error.borrow_mut().get_or_insert(error);
        }
    }
    fn native(&self) -> &Scrollbar {
        unsafe { &*self.owner.Get() }
    }
    fn ApplyMacEffects(&self, effects: Vec<animation::Effect>) -> io::Result<()> {
        for effect in effects {
            match effect {
                animation::Effect::Cancel(timer) => {
                    if let Some((_, token)) = self.mac_tokens.borrow_mut().remove(&timer) {
                        self.frame.CancelScrollbarTimer(token);
                    }
                }
                animation::Effect::Schedule {
                    timer,
                    generation,
                    delay_us,
                } => {
                    let token = self.frame.StartScrollbarTimer(
                        Duration::from_micros(delay_us),
                        ScrollbarTimerTask {
                            scrollbar_identity: self.owner.Get() as usize,
                            generation,
                            kind: ScrollbarTimerKind::Mac(timer),
                        },
                    )?;
                    self.mac_tokens
                        .borrow_mut()
                        .insert(timer, (generation, token));
                }
                animation::Effect::Publish {
                    thumb,
                    track,
                    width,
                    thumb_dirty,
                    track_dirty,
                    hidden,
                } => self.frame.PublishMacScrollbarAnimation(
                    self.controls.as_ref(),
                    &self.owner,
                    (thumb, track, width, thumb_dirty, track_dirty, hidden),
                ),
            }
        }
        Ok(())
    }
    fn CheckError(&self) {
        if let Some(error) = self.error.borrow_mut().take() {
            std::panic::panic_any(error);
        }
    }
}
impl crate::core::input::event_handler::Scrollbar for NativePointerScrollbar {
    fn HandleGestureTapOrPress(&self, event: &WebGestureEvent) -> bool {
        let handled = scrollbar::HandleGestureTapOrPress(self, event);
        self.CheckError();
        handled
    }
    fn Pressed(&self) -> bool {
        self.native().PressedPart() != ScrollbarPart::kNoPart
    }
    fn ThumbPressed(&self) -> bool {
        self.native().PressedPart() == ScrollbarPart::kThumbPart
    }
    fn Enabled(&self) -> bool {
        self.native().Enabled()
    }
    fn MouseDown(&self, event: &WebMouseEvent) {
        scrollbar::MouseDown(self, event);
        self.CheckError();
    }
    fn MouseUp(&self, event: &WebMouseEvent) {
        scrollbar::MouseUp(self, event);
        self.CheckError();
    }
    fn MouseMoved(&self, event: &WebMouseEvent) {
        scrollbar::MouseMoved(self, event);
        self.CheckError();
    }
    fn MouseEntered(&self) {
        scrollbar::MouseEntered(self);
        self.CheckError();
    }
    fn MouseExited(&self) {
        scrollbar::MouseExited(self);
        self.CheckError();
    }
    fn HandlePointerEvent(&self, event: &WebPointerEvent) -> bool {
        let handled = scrollbar::HandlePointerEvent(self, event);
        if let Some(error) = self.error.borrow_mut().take() {
            std::panic::panic_any(error);
        }
        handled
    }
}
// Scrollbar input source over the native Scrollbar (scrollbar.cc).
impl ScrollbarSource for NativePointerScrollbar {
    fn HoveredPart(&self) -> ScrollbarPart {
        self.native().HoveredPart()
    }
    fn CurrentPosition(&self) -> f32 {
        self.native().CurrentPos()
    }
    fn TrackPosition(&self) -> i32 {
        self.native()
            .ThemeGeometryAt(self.native().CurrentPos())
            .track_position
    }
    fn MiddleClickAutoscrollEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::MiddleClickAutoscrollEnabled()
    }
    fn ShouldCenterOnThumb(&self, event: &WebMouseEvent) -> bool {
        scrollbar_theme::ShouldCenterOnThumb(self.MouseTheme(), event)
    }
    fn ShouldDragDocumentInsteadOfThumb(&self, event: &WebMouseEvent) -> bool {
        scrollbar_theme::ShouldDragDocumentInsteadOfThumb(self.MouseTheme(), event)
    }
    fn ShouldSnapBackToDragOrigin(&self, event: &WebMouseEvent) -> bool {
        let point = event.PositionInRootFrame();
        let local = self.ConvertFromRootFrame(gfx::Point::new(
            point.x().floor() as i32,
            point.y().floor() as i32,
        ));
        let track = self
            .native()
            .ThemeGeometryAt(self.native().CurrentPos())
            .track_rect;
        scrollbar_theme::ShouldSnapBackToDragOrigin(
            self.MouseTheme(),
            self.Horizontal(),
            if self.Horizontal() {
                track.height()
            } else {
                track.width()
            },
            local,
        )
    }
    fn InitialAutoscrollTimerDelay(&self) -> Duration {
        if matches!(self.MouseTheme(), scrollbar_theme::MouseTheme::Mac) {
            foundation::scrollbar_theme_settings::ScrollbarThemeSettings::MacInitialAutoscrollTimerDelay()
        } else {
            Duration::from_millis(250)
        }
    }
    fn MouseEnteredScrollbar(&self) {
        self.Interaction(
            layout::values::NativeScrollbarInteraction::Entered,
        );
    }
    fn MouseExitedScrollbar(&self) {
        self.Interaction(
            layout::values::NativeScrollbarInteraction::Exited,
        );
    }
    fn MouseCapturedScrollbar(&self) {
        self.Interaction(
            layout::values::NativeScrollbarInteraction::Captured,
        );
    }
    fn MouseReleasedScrollbar(&self) {
        self.Interaction(
            layout::values::NativeScrollbarInteraction::Released,
        );
    }
    fn UsesFluentOverlayScrollbars(&self) -> bool {
        !self.native().IsCustomScrollbar()
            && self.native().IsOverlayScrollbar()
            && foundation::scrollbar_theme_settings::ScrollbarThemeSettings::FluentScrollbarsEnabled(
            )
    }
    fn InvalidateThumb(&self) {
        self.native().InvalidatePaintForInput();
    }
    fn SetPaintArtifactCompositorNeedsUpdate(&self) {
        self.frame.ScrollbarPaintArtifactCompositorNeedsUpdate();
    }
    fn InputState(&self) -> &dom_values::scrollbar_input_state::ScrollbarInputState {
        self.native().InputState()
    }
    fn Connected(&self) -> bool {
        self.native().IsConnectedToScrollableArea()
    }
    fn Horizontal(&self) -> bool {
        self.native().Orientation() == ScrollbarOrientation::kHorizontalScrollbar
    }
    fn ThumbPressed(&self) -> bool {
        self.native().PressedPart() == ScrollbarPart::kThumbPart
    }
    fn SetThumbPressed(&self, pressed: bool, event_type: Type) {
        self.SetPressedPart(
            if pressed {
                ScrollbarPart::kThumbPart
            } else {
                ScrollbarPart::kNoPart
            },
            event_type,
        );
    }
    fn IsThumbAtRootFramePoint(&self, point: gfx::Point) -> bool {
        self.native()
            .HitTestScrollbarPoint(self.ConvertFromRootFrame(point))
            == ScrollbarPart::kThumbPart
    }
    fn ConvertFromRootFrame(&self, point: gfx::Point) -> gfx::Point {
        self.frame
            .ScrollbarPointFromRootFrame(&self.owner, point)
    }
    fn ThumbGeometry(&self) -> ThumbGeometry {
        let value = self.native().ThemeGeometryAt(self.native().CurrentPos());
        ThumbGeometry {
            position: value.thumb_position,
            length: value.thumb_length,
            track_length: value.track_length,
        }
    }
    fn ScrollOffsets(&self) -> ScrollOffsets {
        let value = self
            .native()
            .InputScrollState()
            .expect("connected scrollbar area");
        ScrollOffsets {
            current: value.current_offset,
            minimum: value.minimum_offset,
            maximum: value.maximum_offset,
        }
    }
    fn ScrollElementId(&self) -> foundation::CompositorElementId {
        self.native()
            .InputScrollState()
            .expect("connected scrollbar area")
            .scroll_element_id
    }
    fn InputEventsScaleFactor(&self) -> f32 {
        self.frame.InputEventsScaleFactor()
    }
    fn InjectScrollbarGesture(&self, request: ScrollbarGesture) {
        if self.error.borrow().is_some() {
            return;
        }
        if let Err(error) = self.frame.InjectScrollbarGesture(request) {
            *self.error.borrow_mut() = Some(error);
        }
    }
    fn PressedPart(&self) -> ScrollbarPart {
        self.native().PressedPart()
    }
    fn SetPressedPart(&self, part: ScrollbarPart, event_type: Type) {
        if self.Connected() {
            for feature in scrollbar::PressedPartUseFeatures(part, self.Horizontal(), event_type)
                .into_iter()
                .flatten()
            {
                self.frame.CountScrollbarUse(feature);
            }
        }
        if self.native().SetPressedPart(part) {
            self.frame.ScrollbarPaintArtifactCompositorNeedsUpdate();
        }
    }
    fn HitTestRootFramePosition(&self, point: gfx::Point) -> ScrollbarPart {
        self.native()
            .HitTestScrollbarPoint(self.ConvertFromRootFrame(point))
    }
    fn TargetThumbGeometry(&self) -> (i32, i32) {
        self.frame.TargetThumbGeometry(&self.owner)
    }
    fn SetHoveredPart(&self, part: ScrollbarPart) {
        if self.native().SetHoveredPart(part) {
            self.frame.ScrollbarPaintArtifactCompositorNeedsUpdate();
        }
    }
    fn StartAutoscrollTimer(&self, delay: Duration) {
        self.StopAutoscrollTimer();
        let state = self.InputState();
        let generation = state
            .autoscroll_timer_generation
            .get()
            .checked_add(1)
            .expect("scrollbar timer generation exhausted");
        state.autoscroll_timer_generation.set(generation);
        state.autoscroll_timer_active.set(true);
        match self.frame.StartScrollbarTimer(
            delay,
            ScrollbarTimerTask {
                scrollbar_identity: self.owner.Get() as usize,
                generation,
                kind: ScrollbarTimerKind::Autoscroll,
            },
        ) {
            Ok(token) => self.timer_token.set(Some(token)),
            Err(error) => {
                state.autoscroll_timer_active.set(false);
                *self.error.borrow_mut() = Some(error);
            }
        }
    }
    fn StopAutoscrollTimer(&self) {
        self.InputState().autoscroll_timer_active.set(false);
        if let Some(token) = self.timer_token.take() {
            self.frame.CancelScrollbarTimer(token);
        }
    }
    fn AutoscrollTimerDelay(&self) -> Duration {
        // CustomScrollbarTheme inherits the base delay; native Mac theme
        // reads the same NSDefaults-updated source global as its initial delay.
        if !self.native().IsCustomScrollbar()
            && self.native().ThemeMetrics().uses_macos_painted_scrollbars
        {
            foundation::scrollbar_theme_settings::ScrollbarThemeSettings::MacAutoscrollTimerDelay()
        } else {
            Duration::from_micros(50_000)
        }
    }
}
struct ResizeTransform(gfx::Transform);
impl PointerResizeTransform for ResizeTransform {
    fn Transform(&self) -> &gfx::Transform {
        &self.0
    }
}
struct NativePointerResizeOwner {
    area: NativePointerResizeArea,
    frame: Rc<FrameScrollbarServices>,
}
fn Point(point: gfx::PointF) -> gfx::Point {
    gfx::Point::new(point.x() as i32, point.y() as i32)
}
impl PointerResizeArea for NativePointerResizeOwner {
    fn IsAbsolutePointInResizeControl(&self, point: gfx::PointF) -> bool {
        self.frame
            .IsAbsolutePointInResizeControl(&self.area, Point(point))
    }
    fn SetInResizeMode(&self, value: bool) {
        self.frame.SetInResizeMode(&self.area, value);
    }
    fn InResizeMode(&self) -> bool {
        self.frame.InResizeMode(&self.area)
    }
    fn HasLayerAndLayoutBox(&self) -> bool {
        self.frame.HasLayerAndLayoutBox(&self.area)
    }
    fn InitializeResizeTransform(&self, point: gfx::PointF) -> Rc<dyn PointerResizeTransform> {
        Rc::new(ResizeTransform(
            self.frame
                .InitializeResizeTransform(&self.area, Point(point)),
        ))
    }
    fn Resize(&self, point: gfx::PointF, transform: &dyn PointerResizeTransform) {
        self.frame
            .Resize(&self.area, Point(point), transform.Transform())
            .expect("pointer resize lifecycle");
    }
}

/// The frame view's Scrollbar and resize-area owners as PointerEventManager
/// and GestureManager reach them (core `LocalFrameView::ScrollControls`).
impl crate::core::frame::local_frame_view::FrameScrollControls for PagePointerScrollControlOwners {
    fn Scrollbar(&self, owner: Persistent<Scrollbar>) -> Rc<dyn crate::core::input::event_handler::Scrollbar> {
        PagePointerScrollControlOwners::Scrollbar(self, owner)
    }
    fn HandleGestureTapOrPress(
        &self,
        owner: Persistent<Scrollbar>,
        event: &WebGestureEvent,
    ) -> Result<bool, ()> {
        PagePointerScrollControlOwners::HandleGestureTapOrPress(self, owner, event).map_err(|_| ())
    }
    fn EnclosingLayerScrollableArea(&self, node: u64) -> Option<Rc<dyn PointerResizeArea>> {
        PagePointerScrollControlOwners::EnclosingLayerScrollableArea(self, node)
    }
    fn Clear(&self) {
        PagePointerScrollControlOwners::Clear(self)
    }
}
