//! ◆ EventHandlingUnit (`crates/interaction/README.md`, "Units"), step C8b:
//! each frame's EventHandler owners. Blink keeps them on LocalFrame
//! (`local_frame.h`: `event_handler_`, created in `LocalFrame::LocalFrame`,
//! local_frame.cc) and on its WebFrameWidgetImpl. Each frame owns its
//! [`FrameEventHandling`]. PageInputControllers holds a weak index for
//! cross-frame input routing.
//!
//! Constructed once per frame: EventHandler's retained identity
//! (`EventHandlerState`), the manager states it binds (mouse, keyboard,
//! pointer, touch, gesture, selection, drag target), its three
//! task-runner timers, EventHandler's manager members and the widget's
//! keyboard state. Constructed once per Page ([`PageInputControllers`]):
//! the DragController and AutoscrollController every attached frame shares.
//! Each manager call takes the input's turn
//! (`event_handler_binding`); see the C8b row for what is left.
//!
//! The unit also holds the code that binds each input to the frame
//! (`event_handler_binding`, `event_handler_frame`) and the bodies of the
//! manager operations that still run on the frame's facade dispatcher
//! (`keyboard_event_manager`, the dispatcher's frame leaves in
//! `event_handler_binding::manager_dispatch`); each moves into
//! its core/input member once the dispatcher services it uses leave the
//! facade.

pub mod event_handler_binding;
pub mod event_handler_frame;
pub mod event_handler_services;
pub mod keyboard_event_manager;
pub use interaction_event_handling::event_handling_unit::mouse_autoscroll;
/// The embedding's VisualViewport / widget coordinate values for the
/// non-located context menu (core `context_menu_coordinates`).
pub use crate::core::frame::context_menu_coordinates as nonlocated_context_menu_coordinates;
pub(crate) mod event_handler_operations;
pub mod input_errors;
pub use interaction_event_handling::event_handling_unit::source_input_managers;

use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    rc::Rc,
};

/// The widget's host input values (the embedding's side of the browser's
/// WebInputEvent IPC, `interaction_input::host`); re-exported as
/// `interaction::input_event`.
pub use interaction_input::host::input_event;
/// The embedding's monotonic clock for host input timestamps.
pub use interaction_input::host::host_event_clock;
/// The widget's MainThreadEventQueue admission and frame-aligned dispatch
/// (main_thread_event_queue.{h,cc}, `interaction_input`); re-exported as
/// `interaction::frame_aligned_input_queue`.
pub use interaction_input::platform::widget::input::frame_aligned_input_queue;

use crate::event_handling_unit::source_input_managers::ResidentCursorOwners;
use interaction_event_handling::WidgetKeyboardState;
use event_handler_binding::frame_handler::IFrameEventHandler;
use crate::core::input::pointer_event_manager::PointerEventManagerState;
use crate::core::input::event_handler::{
    EventHandlerTimerTask, EventHandlerTimers,
};
use interaction_default::core::layout::layout_shift_tracker::LayoutShiftInputTracker;
use interaction_hit_testing::frame::FrameTaskHandle;
use crate::InteractionFrameId;

/// The Page's input controllers (page.h `drag_controller_`,
/// `autoscroll_controller_`, both constructed in Page::Page, page.cc), owned
/// by the Page's EventHandlingUnit and shared by every frame it attaches.
/// Core input reaches them through the turn
/// (`LocalFramePage::GetDragController` / `GetAutoscrollController`).
#[derive(Default)]
pub(crate) struct PageInputControllers {
    pub(crate) preferences: crate::embedder::InputPreferences,
    /// Page::GetDragController() (drag_controller.h).
    drag_controller: interaction_default::core::page::drag_controller::DragController,
    /// The AutoscrollController with its host (the local root's
    /// WebFrameWidget and ChromeClient autoscroll and cursor notifications,
    /// ScrollManager's stop), created once by `InteractionEngine::
    /// EnsureScrollOwners` when the Page's first frame assembles its scroll
    /// owners.
    autoscroll: OnceCell<Rc<mouse_autoscroll::PageMouseAutoscroll>>,
    /// The Page's LocalFrames by frame-tree identity, as EventHandler reaches
    /// other frames (FrameTree::Parent, HTMLFrameOwnerElement::ContentFrame,
    /// Node::GetDocument().GetFrame()). Each entry is the frame's EventHandler
    /// owners, held weakly: the frame's `Interaction` owns them.
    frames: RefCell<HashMap<InteractionFrameId, std::rc::Weak<FrameEventHandling>>>,
    /// WebFrameWidgetImpl's cursor (the HitTestingUnit): the widget's last
    /// cursor and EventHandler's cursor selection, reached by every frame's
    /// EventHandler through the local root's widget.
    pub hit_testing: crate::hit_testing_unit::HitTestingUnit,
    /// ChromeClient::SetCursorOverridden: the middle-click autoscroll's
    /// panning cursor overrides EventHandler's cursor updates until it stops.
    cursor_overridden: std::cell::Cell<bool>,
    /// HitTestCache's proof for the last cursor update (layout_view.h
    /// hit_test_cache_): the local root's view revision, Document
    /// collection-membership key and revision, and the mouse point in the
    /// root frame. The same proof under the same point reuses the last hit.
    cursor_hit_test: std::cell::Cell<Option<((u64, u64, u64), (u32, u32))>>,
}

pub(crate) use interaction_event_handling::CursorRefresh;

/// What EventHandler::UpdateCursor did for the widget
/// ([`PageInputControllers::UpdateCursor`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorUpdate {
    /// No hit test ran. The refresh had no subscriber or the hit proof
    /// and mouse point were unchanged.
    Coalesced,
    /// The cursor was selected and set (the widget hears only a change).
    Updated,
    /// The middle-click autoscroll's cursor overrides EventHandler's.
    Overridden,
    /// The local root's style, layout or PrePaint is not clean: EventHandler
    /// waits for the next clean lifecycle (a transient state, not a failure).
    NotReady,
    Failed(crate::hit_testing_unit::cursor::ResidentCursorError),
}

impl PageInputControllers {
    /// The attached frame's EventHandler owners.
    pub(crate) fn Frame(&self, frame: InteractionFrameId) -> Option<Rc<FrameEventHandling>> {
        self.frames.borrow().get(&frame)?.upgrade()
    }

    /// The attached frames' identities.
    pub(crate) fn FrameIds(&self) -> Vec<InteractionFrameId> {
        self.frames.borrow().keys().copied().collect()
    }

    /// The EventHandler identity of `frame` (the identity its turn binds).
    pub(crate) fn Identity(&self, frame: InteractionFrameId) -> Option<Rc<()>> {
        Some(self.Frame(frame)?.source_input.pointer_frame.identity.clone())
    }

    /// The frame-tree identity of the frame whose EventHandler has
    /// `identity`.
    pub(crate) fn FrameOf(&self, identity: &Rc<()>) -> Option<InteractionFrameId> {
        self.frames.borrow().iter().find_map(|(frame, handling)| {
            handling
                .upgrade()
                .is_some_and(|handling| {
                    Rc::ptr_eq(identity, &handling.source_input.pointer_frame.identity)
                })
                .then_some(*frame)
        })
    }

    /// The frame's bound EventHandler source (its Interaction, Document and
    /// embedding), once the embedding bound it.
    pub(crate) fn Source(
        &self,
        frame: InteractionFrameId,
    ) -> Option<Rc<event_handler_binding::PageEventHandlerSource>> {
        self.Frame(frame)?.Source()
    }

    /// Node::GetDocument().GetFrame(): the attached frame whose current
    /// Document holds `node`.
    pub(crate) fn FrameOfNode(&self, node: &dom::Node) -> Option<InteractionFrameId> {
        self.frames.borrow().iter().find_map(|(frame, weak)| {
            let source = weak.upgrade()?.Source()?;
            let dom = source.document.try_borrow().ok()?;
            node.Index(dom.GetDocument())?;
            Some(*frame)
        })
    }

    /// LocalFrame::NotifyUserActivation's history half over the frame tree
    /// (local_frame.cc:3064-3071, LocalFrame::SetHadUserInteraction, in
    /// Frame::NotifyUserActivationInFrameTree's order, frame.cc:306-344):
    /// each reached frame records the interaction on its own Document. The
    /// frame `frame` reaches the tree through its FrameHost.
    pub fn NotifyHistoryUserActivation(
        &self,
        frame: InteractionFrameId,
        now: interaction_input::base::time::time::TimeTicks,
    ) {
        let Some(source) = self.Source(frame) else {
            return;
        };
        let Some(host) = source.interaction.units.frame_host.borrow().clone() else {
            return;
        };
        interaction_default::core::frame::user_activation::NotifyUserActivationInFrameTree(
            &*host.host,
            frame,
            &mut |reached| {
                if let Some(source) = self.Source(reached) {
                    source
                        .interaction
                        .NotifyHistoryUserActivationForFrame(&source.document, now);
                }
            },
        );
    }

    /// Install after resolving the root. A nested bind may have already
    /// installed the Page's controller while the host was running.
    pub(crate) fn InstallAutoscroll(
        &self,
        engine: Rc<dyn interaction_event_handling::IAutoscrollEngine>,
        stop: Rc<dyn interaction_event_handling::autoscroll::AutoscrollStopServices>,
    ) {
        self.autoscroll.get_or_init(|| mouse_autoscroll::PageMouseAutoscroll::new(engine, stop));
    }

    pub(crate) fn AutoscrollServices(&self) -> Option<&Rc<mouse_autoscroll::PageMouseAutoscroll>> {
        self.autoscroll.get()
    }

    /// A same-document navigation stops the active controller.
    pub(crate) fn StopAutoscroll(&self) {
        use crate::embedder::scroll::ScrollAutoscrollController;
        if let Some(controller) = self.AutoscrollServices() {
            controller.StopAutoscroll();
        }
    }

    /// LocalFrame::ConsumeHistoryUserActivation (local_frame.cc:3083-3092):
    /// every local frame of the Page consumes its history user activation;
    /// transient activation is left unchanged.
    pub fn ConsumeHistoryUserActivation(&self, frame: InteractionFrameId) {
        let Some(source) = self.Source(frame) else {
            return;
        };
        let Some(host) = source.interaction.units.frame_host.borrow().clone() else {
            return;
        };
        interaction_default::core::frame::user_activation::ConsumeHistoryUserActivationInFrameTree(
            &*host.host,
            &mut |reached| {
                if let Some(source) = self.Source(reached) {
                    source.interaction.ConsumeHistoryUserActivationForFrame();
                }
            },
        );
    }

    /// Page::IsCursorVisible. Software widgets currently have no OS
    /// cursor hiding mode. Both hover paths consult this same Page fact.
    pub(crate) fn IsCursorVisible(&self) -> bool {
        true
    }

    /// ChromeClient::SetCursorOverridden.
    pub fn SetCursorOverridden(&self, overridden: bool) {
        self.cursor_overridden.set(overridden);
    }

    /// Whether the middle-click autoscroll's cursor overrides EventHandler's.
    pub fn CursorOverridden(&self) -> bool {
        self.cursor_overridden.get()
    }

    pub(crate) fn FlushScrollbarActivities(&self, root: InteractionFrameId) {
        let Some(source) = self.Source(root) else { return };
        let Some(host) = source.interaction.FrameHost() else { return };
        Self::DispatchScrollbarActivities(&source.interaction, &host, root);
    }

    fn DispatchScrollbarActivities(
        frame: &crate::Interaction<'_>,
        host: &crate::frame_host::FrameHostBinding,
        root: InteractionFrameId,
    ) {
        // Scrollbar::MouseDown / MouseUp / MouseMoved activity the Layout
        // ScrollableArea recorded (scrollbar.cc) reaches the frame's
        // scrollbar controls first.
        let mut activities = None;
        host.host.Apply(root, crate::frame_host::FrameMutation::TakeScrollbarActivities(&mut activities));
        if let Some(activities) = activities {
            if let Some(scroll) = frame.units.ScrollingEngine() {
                if let Err(error) = scroll.Activities(frame, activities) {
                    std::panic::panic_any(error);
                }
            }
        }
    }

    /// EventHandler::CursorUpdateTimerFired and UpdateCursor
    /// (event_handler.cc:497-535). Re-hit from the local root since another
    /// frame may now cover the one that scheduled the timer. Only lifecycle
    /// updates consume pending scrollbar activities.
    pub(crate) fn UpdateCursor(
        &self,
        root: InteractionFrameId,
        refresh: CursorRefresh,
        image_failures: &mut Vec<crate::hit_testing_unit::cursor::ResidentCursorImageFailure>,
    ) -> CursorUpdate {
        use crate::hit_testing_unit::cursor::ResidentCursorError;
        use interaction_hit_testing::prepared::WithPreparedHitTest;
        use interaction_hit_testing::core::layout::{
            hit_test_location::HitTestLocation, hit_test_request::RequestType,
        };
        let Some(source) = self.Source(root) else {
            return CursorUpdate::Failed(ResidentCursorError::MissingFrameGeometry);
        };
        let Some(host) = source.interaction.units.frame_host.borrow().clone() else {
            return CursorUpdate::Failed(ResidentCursorError::MissingFrameGeometry);
        };
        if matches!(refresh, CursorRefresh::Lifecycle { .. }) {
            Self::DispatchScrollbarActivities(&source.interaction, &host, root);
        }
        // Scrollbar delivery may reenter the widget and cancel a subscription.
        // A queued timer also needs a live listener when it actually fires.
        let Some(handler) = source.interaction.units.EventHandlingEngine() else {
            return CursorUpdate::Coalesced;
        };
        if !handler.ListensForCursorRefresh(refresh) {
            return CursorUpdate::Coalesced;
        }
        if self.CursorOverridden() {
            return CursorUpdate::Overridden;
        }
        let mouse = &source.Input().source_input.mouse;
        // WebFrameWidgetImpl's cursor over a widget the mouse left is the
        // default pointer.
        if mouse.IsMousePositionUnknown() {
            self.cursor_hit_test.set(None);
            self.hit_testing.SetCursor(crate::cursor::Cursor::default());
            return CursorUpdate::Updated;
        }
        let viewport_point = mouse.LastKnownMousePositionInViewport();
        // EventHandler::SelectCursor reads a clean tree without advancing
        // the lifecycle. Take the cache key, transform and hit from the same
        // FrameView, then release it before invoking the hit frame's policy.
        let read = host.ReadView(|view| {
            // A timer is a forced refresh. Its completed layout can be
            // queried even when a pending frame prevents caching the hit.
            let key = view.view.cursor_cache_key.filter(|_| view.IsPrePaintClean());
            match refresh {
                CursorRefresh::Lifecycle { .. } if key.is_none() => return Err(CursorUpdate::NotReady),
                CursorRefresh::Timer if !view.layout.Query().HasCompletedLayoutForHitTest() => {
                    return Err(CursorUpdate::NotReady);
                }
                _ => {}
            }
            let point = view.ViewportToRootFrame(viewport_point);
            let proof = key.map(|key| (key, (point.x().to_bits(), point.y().to_bits())));
            if matches!(refresh, CursorRefresh::Lifecycle { force: false })
                && self.cursor_hit_test.get() == proof
            {
                return Err(CursorUpdate::Coalesced);
            }
            // Even a forced refresh at the same point must retry on failure.
            self.cursor_hit_test.set(None);
            let screen = view.page.cursor_screen_info.ok_or(CursorUpdate::Failed(
                ResidentCursorError::MissingHostCursorMetrics,
            ))?;
            let traversal = source.interaction.units.HitTestTraversal();
            let hit = WithPreparedHitTest(view, traversal.as_deref(), |query| {
                query.HitTestInLocalFrame(
                    HitTestLocation::FromPointF(point),
                    RequestType::kReadOnly as u32 | RequestType::kAllowChildFrameContent as u32,
                )
            })
            .map_err(|_| CursorUpdate::NotReady)?
            .map_err(|error| CursorUpdate::Failed(ResidentCursorError::HitTest(error)))?;
            Ok((proof, screen, hit))
        });
        let (proof, screen, hit) = match read {
            Ok(Ok(value)) => value,
            Ok(Err(update)) => return update,
            Err(_) => return CursorUpdate::Failed(ResidentCursorError::MissingFrameGeometry),
        };
        // The embedding may have reentered during the prepared hit test.
        if !handler.ListensForCursorRefresh(refresh) {
            return CursorUpdate::Coalesced;
        }
        // result.InnerNodeFrame()'s EventHandler selects the cursor; with no
        // node the local root's SelectAutoCursor picks the pointer.
        if let Some(frame_source) = hit.result
            .InnerNode()
            .and_then(|node| self.FrameOfNode(node))
            .and_then(|frame| self.Source(frame))
        {
            match self.hit_testing.SelectAndSetCursorForHitTestResult(
                &frame_source.interaction,
                &hit.location,
                &hit.result,
                screen,
                image_failures,
            ) {
                Ok(_) => {}
                Err(ResidentCursorError::PrePaintNotReady) => return CursorUpdate::NotReady,
                Err(error) => return CursorUpdate::Failed(error),
            }
        } else {
            self.hit_testing.SetCursor(crate::cursor::Cursor::default());
        }
        self.cursor_hit_test.set(proof);
        CursorUpdate::Updated
    }
}

/// One LocalFrame's EventHandler owners.
pub(crate) struct FrameEventHandling {
    /// EventHandler's retained state and the manager states it binds.
    pub(crate) source_input: ResidentCursorOwners,
    /// LocalFrame::GetPage() is fixed at construction. A standalone frame
    /// receives its own controllers.
    page: Rc<PageInputControllers>,
    /// The frame's LocalFrameView for the managers: its `FrameView` reads
    /// and the frame's upward doors, once the frame is attached
    /// ([`AttachEventHandler`]).
    pub(crate) mouse_frame_geometry:
        Rc<RefCell<Option<crate::event_dispatcher::MouseFrameGeometryRef>>>,
    /// LocalFrameView::GetLayoutShiftTracker()'s input half
    /// (layout_shift_tracker.cc:708-788), constructed per frame Document over
    /// the frame's FrameScheduler.
    layout_shift_tracker: RefCell<Option<Rc<LayoutShiftInputTracker>>>,
    /// The frame's FrameSelection / FrameCaret paint state Paint reads
    /// (EventHandler suspends the caret blink during a press,
    /// event_handler.cc:1650).
    editing_state: RefCell<Option<Rc<layout::values::LayoutEditingState>>>,
    pub(crate) widget_cursor_control: Rc<
        RefCell<
            interaction_input::platform::widget::input::cursor_control_handler::WidgetCursorControl,
        >,
    >,
    /// The local root owns the suppression bit shared by key and character
    /// events. Each invocation borrows it through the live widget binding.
    pub(crate) widget_keyboard: WidgetKeyboardState,
    /// EventHandler's hover, cursor-update and active-interval timers
    /// (event_handler.cc:273-276,299-302), bound to the frame's task runner
    /// when its embedding binds.
    timers: RefCell<Option<Rc<EventHandlerTimers>>>,
    /// Only the full widget installs a LocalFrame input handler. DOM events,
    /// cursor queries and wheel-only input keep the shared frame state above.
    handler: OnceCell<Box<dyn IFrameEventHandler>>,
    /// The frame's EventHandler source, once the frame attached
    /// ([`AttachEventHandler`]; the frame's Interaction owns it).
    source: RefCell<std::rc::Weak<event_handler_binding::PageEventHandlerSource>>,
}

impl FrameEventHandling {
    pub(crate) fn new(page: Rc<PageInputControllers>) -> Self {
        Self {
            source_input: Default::default(),
            page,
            mouse_frame_geometry: Rc::new(RefCell::new(None)),
            layout_shift_tracker: RefCell::new(None),
            editing_state: RefCell::new(None),
            widget_cursor_control: Default::default(),
            widget_keyboard: Default::default(),
            timers: RefCell::new(None),
            handler: OnceCell::new(),
            source: RefCell::new(std::rc::Weak::new()),
        }
    }

    /// The frame's EventHandler source, once bound.
    pub(crate) fn Source(&self) -> Option<Rc<event_handler_binding::PageEventHandlerSource>> {
        self.source.borrow().upgrade()
    }

    /// [`AttachEventHandler`] bound the frame's source.
    pub(crate) fn SetSource(&self, source: &Rc<event_handler_binding::PageEventHandlerSource>) {
        *self.source.borrow_mut() = Rc::downgrade(source);
    }

    /// LocalFrame::GetPage()'s input controllers.
    pub(crate) fn Page(&self) -> Rc<PageInputControllers> {
        self.page.clone()
    }

    /// Page::GetDragController().
    pub(crate) fn DragController(
        &self,
    ) -> &interaction_default::core::page::drag_controller::DragController {
        &self.page.drag_controller
    }

    /// The Page's AutoscrollController host, once the embedding set it.
    pub(crate) fn AutoscrollServices(&self) -> Option<&mouse_autoscroll::PageMouseAutoscroll> {
        self.page.AutoscrollServices().map(Rc::as_ref)
    }

    /// The key DragController observes this frame's Document by
    /// (its ExecutionContextLifecycleObserver context, drag_controller.h):
    /// the frame's EventHandler identity.
    pub(crate) fn ExecutionContextKey(&self) -> usize {
        Rc::as_ptr(&self.source_input.pointer_frame.identity) as *const () as usize
    }

    /// LocalFrame::LocalFrame / DidAttachDocument for the frame's EventHandler
    /// owners (local_frame.cc:1021-1030; event_handler.cc:269-302): its
    /// timers on LocalFrame::GetTaskRunner(TaskType::kUserInteraction), the
    /// managers' LocalFrameView over the frame's upward doors and the
    /// LocalFrameView's LayoutShiftTracker, all over `attachment`.
    fn BindFrame(
        &self,
        frame: InteractionFrameId,
        attachment: &crate::frame_attachment::FrameAttachment,
    ) {
        if let Some(timers) = self.timers.borrow_mut().take() {
            timers.StopAll();
        }
        let state = self.source_input.EventHandlerState();
        let timers = EventHandlerTimers::new(
            attachment.scheduler.clone(),
            frame,
            &state,
            &self.source_input.pointer_frame.identity,
        );
        *self.timers.borrow_mut() = Some(Rc::new(timers));
        *self.mouse_frame_geometry.borrow_mut() =
            Some(Rc::new(crate::event_dispatcher::MouseFrame::new(
                attachment.Binding(frame),
                attachment.chrome.clone(),
                attachment.client.clone(),
                attachment.scheduler.clone(),
            )));
        // TimestampBasedCLSTracking is experimental in Chromium; the default
        // document-task timer branch serves normal Page input.
        let tracker = LayoutShiftInputTracker::new(attachment.scheduler.clone(), frame, false);
        *self.layout_shift_tracker.borrow_mut() = Some(Rc::new(tracker));
        *self.editing_state.borrow_mut() = Some(attachment.editing.clone());
    }

    /// The frame's FrameCaret / FrameSelection paint state, once attached.
    pub(crate) fn EditingState(&self) -> Option<Rc<layout::values::LayoutEditingState>> {
        self.editing_state.borrow().clone()
    }

    pub(crate) fn Timers(&self) -> Option<Rc<EventHandlerTimers>> {
        self.timers.borrow().clone()
    }

    /// EventHandler::Clear's hover, cursor-update and active-interval timer
    /// stops (event_handler.cc:328-330).
    pub(crate) fn StopTimers(&self) {
        if let Some(timers) = self.Timers() {
            timers.StopAll();
        }
    }

    /// A task the frame's FrameScheduler fired that one of the frame's
    /// TaskRunnerTimers posted (`InteractionMutation::RunTask`): an
    /// EventHandler timer's task to run, or the LayoutShiftTracker's empty
    /// TimerFired (consumed here). None when `handle` is neither's.
    pub(crate) fn TakeTimerTask(&self, handle: FrameTaskHandle) -> Option<EventHandlerTimerTask> {
        if let Some(task) = self.Timers().and_then(|timers| timers.TakeTask(handle)) {
            return Some(task);
        }
        if let Some(tracker) = self.LayoutShiftTracker() {
            tracker.TakeTask(handle);
        }
        None
    }

    /// LocalFrameView::GetLayoutShiftTracker(), once the frame is attached.
    pub(crate) fn LayoutShiftTracker(&self) -> Option<Rc<LayoutShiftInputTracker>> {
        self.layout_shift_tracker.borrow().clone()
    }

    pub(crate) fn Handler(&self) -> Option<&dyn IFrameEventHandler> {
        self.handler.get().map(Box::as_ref)
    }

    /// Capture queries and node removal never create an input manager.
    pub(crate) fn PointerState(&self) -> Option<&PointerEventManagerState> {
        self.Handler()?.PointerState()
    }

    pub(crate) fn ClearPointerAndGestureState(&self) {
        if let Some(handler) = self.Handler() {
            handler.ClearPointerAndGestureState();
        }
    }
}

pub(crate) struct EventHandlingUnit {
    /// The Page's DragController and AutoscrollController, constructed once
    /// with the Page (page.cc Page::Page).
    page: Rc<PageInputControllers>,
    /// The widget's MainThreadEventQueue: WidgetInputHandlerManager's
    /// `input_event_queue_` (widget_input_handler_manager.cc:307-312),
    /// constructed once with the widget's input handling.
    main_thread_event_queue: frame_aligned_input_queue::FrameAlignedInputQueue,
}

impl EventHandlingUnit {
    /// WidgetBase::InitializeCompositing creates the widget's
    /// WidgetInputHandlerManager (widget_base.cc:264-269), which constructs
    /// its MainThreadEventQueue over the embedding's input clock.
    pub fn new(
        input_clock: std::sync::Arc<dyn host_event_clock::HostInputClock>,
        preferences: crate::embedder::InputPreferences,
        detector: Option<Box<dyn crate::engine::components::IGestureDetectionEngine>>,
    ) -> Self {
        Self {
            page: Rc::new(PageInputControllers {
                drag_controller: interaction_default::core::page::drag_controller::DragController::new(preferences.drag),
                preferences,
                ..Default::default()
            }),
            main_thread_event_queue: frame_aligned_input_queue::FrameAlignedInputQueue::new(
                input_clock,
                preferences.scroll,
                detector,
            ),
        }
    }

    /// The widget's MainThreadEventQueue (WidgetInputHandlerManager::
    /// input_event_queue_); host input is admitted and dispatched through it.
    pub(crate) fn MainThreadEventQueue(&self) -> &frame_aligned_input_queue::FrameAlignedInputQueue {
        &self.main_thread_event_queue
    }

    /// LocalFrame::Init publishes the frame to its Page's other input handlers.
    pub(crate) fn AttachFrame(&self, frame: InteractionFrameId, handling: &Rc<FrameEventHandling>) {
        // WebViewImpl::ApplyWebPreferences (web_view_impl.cc:1884).
        // Install defaults for each new frame before receiving input.
        let input = &handling.source_input;
        let mut settings = input.frame_view.settings.get();
        settings.show_context_menu_on_mouse_up = self.page.preferences.context_menu_on_mouse_up;
        settings.touch_drag_drop_enabled = self.page.preferences.touch_drag_drop_enabled;
        settings.touch_drag_end_context_menu = self.page.preferences.touch_drag_end_context_menu;
        settings.touch_drag_on_short_press = self.page.preferences.touch_drag_on_short_press;
        settings.text_fragment_tap_opens_context_menu = self.page.preferences.text_fragment_tap_opens_context_menu;
        input.frame_view.settings.set(settings);
        input.mouse.SetInputPreferences(self.page.preferences);
        self.page.frames.borrow_mut().insert(frame, Rc::downgrade(handling));
    }

    /// LocalFrame::Detach can run after another Document has already
    /// registered the same id. Only unregister the outgoing binding.
    pub(crate) fn DetachFrame(&self, frame: InteractionFrameId, handling: &FrameEventHandling) {
        {
            let mut frames = self.page.frames.borrow_mut();
            if frames.get(&frame).is_some_and(|entry| std::ptr::eq(entry.as_ptr(), handling)) {
                frames.remove(&frame);
            }
        }
        // DragController::ContextDestroyed (drag_controller.cc) can reenter
        // the Page. It observes the execution context, not the reusable id.
        let drag = handling.DragController();
        if drag.ObservesExecutionContext(handling.ExecutionContextKey()) {
            drag.ContextDestroyed();
        }
    }

    /// The Page's input controllers.
    pub(crate) fn Page(&self) -> &Rc<PageInputControllers> {
        &self.page
    }
}

/// LocalFrame::LocalFrame and LocalFrame::DidAttachDocument for the frame's
/// EventHandler (local_frame.cc:1021-1030, event_handler.cc:269-302): binds
/// the frame's EventHandler owners to its upward doors (its timers on the
/// FrameScheduler, the managers' LocalFrameView, the LayoutShiftTracker) and
/// returns the frame's EventHandler source over `document`, which the frame's
/// Interaction owns. `InteractionEngine::Attach` calls it for every frame,
/// the main frame and an iframe alike.
pub(crate) fn AttachEventHandler(
    interaction: &crate::frame::Interaction<'static>,
    frame: InteractionFrameId,
    document: &crate::InteractionDocument,
    attachment: &crate::frame_attachment::FrameAttachment,
    handler: Option<Box<dyn IFrameEventHandler>>,
) -> Rc<event_handler_binding::PageEventHandlerSource> {
    let handling = interaction.units.AttachedInput();
    if let Some(handler) = handler {
        assert!(handling.handler.set(handler).is_ok(), "duplicate LocalFrame input handler");
    }
    handling.BindFrame(frame, attachment);
    let source = Rc::new(event_handler_binding::PageEventHandlerSource {
        interaction: interaction.clone(),
        document: document.clone(),
        frame,
        chrome: attachment.chrome.clone(),
        scheduler: attachment.scheduler.clone(),
        event_handler_registry: attachment.event_handler_registry.clone(),
    });
    // The frame tree reaches the frame's EventHandler through its unit entry
    // (`PageInputControllers::Source`).
    handling.SetSource(&source);
    source
}
