//! ◆ EventHandlingUnit (`crates/interaction/README.md`, "Units"), step C8b:
//! each frame's EventHandler owners. Blink keeps them on LocalFrame
//! (`local_frame.h`: `event_handler_`, created in `LocalFrame::LocalFrame`,
//! local_frame.cc) and on its WebFrameWidgetImpl; here the unit keeps one
//! [`FrameEventHandling`] per attached frame, and the frame's turn scope
//! (`FrameUnits::event_handling`) shares it.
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
pub(crate) mod file_input_drop;
pub mod keyboard_event_manager;
pub use interaction_event_handling::event_handling_unit::mouse_autoscroll;
/// The embedding's VisualViewport / widget coordinate values for the
/// non-located context menu (core `context_menu_coordinates`).
pub use crate::core::frame::context_menu_coordinates as nonlocated_context_menu_coordinates;
pub(crate) mod event_handler_operations;
pub mod input_errors;
pub use interaction_event_handling::event_handling_unit::source_input_managers;

use std::{cell::RefCell, collections::HashMap, rc::Rc};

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

use crate::frame::PointerInputBinding;
use crate::event_handling_unit::source_input_managers::ResidentCursorOwners;
use crate::core::frame::web_frame_widget_impl::WidgetKeyboardState;
use crate::event_handling_unit::event_handler_operations::PageEventHandlerOperations;
use crate::core::input::event_handler_managers::EventHandlerManagerStates;
use crate::core::input::event_handler::{
    EventHandler, EventHandlerManagers, EventHandlerMembers, EventHandlerTimerTask,
    EventHandlerTimers,
};
use interaction_default::core::layout::layout_shift_tracker::LayoutShiftInputTracker;
use interaction_hit_testing::frame::FrameTaskHandle;
use crate::event_handling_unit::event_handler_frame::{
    PageEventHandlerFrame, PageEventHandlerFrameOwners, RequiredEventHandlerPort,
};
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
    pub drag_controller: Rc<interaction_default::core::page::drag_controller::DragController>,
    /// Page::GetAutoscrollController() (autoscroll_controller.h); its
    /// algorithms borrow the calling frame's services
    /// (`AutoscrollController::WithState`).
    pub autoscroll_controller:
        Rc<interaction_default::core::page::autoscroll_controller::AutoscrollControllerState>,
    /// The AutoscrollController with its host (the local root's
    /// WebFrameWidget and ChromeClient autoscroll and cursor notifications,
    /// ScrollManager's stop), created once by `InteractionEngine::
    /// EnsureScrollOwners` when the Page's first frame assembles its scroll
    /// owners.
    pub autoscroll_services:
        RefCell<Option<Rc<crate::event_handling_unit::mouse_autoscroll::PageMouseAutoscroll>>>,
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

/// What EventHandler::UpdateCursor did for the widget
/// ([`PageInputControllers::UpdateCursor`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorUpdate {
    /// The HitTestCache proof and the mouse point are unchanged: no hit test
    /// ran.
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
        let arena = node.ArenaId();
        self.FrameIds().into_iter().find(|frame| {
            self.Source(*frame).is_some_and(|source| {
                source.document.borrow().GetDocument().ArenaId() == arena
            })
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

    /// A same-document navigation stops the active controller. Release
    /// the service borrow before calling back into the frame.
    pub(crate) fn StopAutoscroll(&self) {
        use crate::embedder::scroll::ScrollAutoscrollController;
        let controller = self.autoscroll_services.borrow().clone();
        if let Some(controller) = controller {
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
        if let Some(activities) = (*host.host).MutateLayout(root, |layout| {
            layout.ScrollMut().TakeNativeScrollbarActivities()
        }) {
            if let Some(scroll) = &frame.units.components.scrolling {
                if let Err(error) = scroll.Activities(frame, activities) {
                    std::panic::panic_any(error);
                }
            }
        }
    }

    /// EventHandler::UpdateCursor of the local root `root` (event_handler.cc:
    /// 2184-2223), run after each lifecycle and input: the scrollbar
    /// activity Layout recorded reaches the frame's scrollbar controls, then,
    /// unless the autoscroll overrides the cursor, the local root hit-tests
    /// the last known mouse position into child frame content (read-only)
    /// and the hit frame's EventHandler selects the cursor
    /// (EventHandler::SelectCursor, WebFrameWidgetImpl::SetCursor). A clean
    /// tree under an unchanged point reuses the last hit (HitTestCache);
    /// `force` re-selects anyway (a changed system cursor size).
    pub fn UpdateCursor(
        &self,
        root: InteractionFrameId,
        force: bool,
        image_failures: &mut Vec<crate::hit_testing_unit::cursor::ResidentCursorImageFailure>,
    ) -> CursorUpdate {
        use crate::hit_testing_unit::cursor::ResidentCursorError;
        use crate::hit_testing_unit::pointer_hit_test::{FramePointerGeometry, PointerGeometryError};
        use interaction_hit_testing::core::layout::{
            hit_test_location::HitTestLocation, hit_test_request::RequestType,
        };
        let Some(source) = self.Source(root) else {
            return CursorUpdate::Failed(ResidentCursorError::MissingFrameGeometry);
        };
        let Some(host) = source.interaction.units.frame_host.borrow().clone() else {
            return CursorUpdate::Failed(ResidentCursorError::MissingFrameGeometry);
        };
        Self::DispatchScrollbarActivities(&source.interaction, &host, root);
        if self.CursorOverridden() {
            return CursorUpdate::Overridden;
        }
        let mouse = source.interaction.units.event_handling.source_input.mouse.clone();
        // WebFrameWidgetImpl's cursor over a widget the mouse left is the
        // default pointer.
        if mouse.IsMousePositionUnknown() {
            self.cursor_hit_test.set(None);
            self.hit_testing.SetCursor(crate::cursor::Cursor::default());
            return CursorUpdate::Updated;
        }
        let viewport_point = mouse.LastKnownMousePositionInViewport();
        let read = host.ReadView(|view| {
            let prepared = view
                .LayoutResult()
                .is_some_and(|result| {
                    layout::result::PaintFragmentCursor::TryFromHandle(result.Handle()).is_some()
                });
            (
                view.view.cursor_cache_key.filter(|_| prepared),
                view.ViewportToRootFrame(viewport_point),
                view.page.cursor_screen_info,
            )
        });
        let Ok((key, point, screen)) = read else {
            return CursorUpdate::Failed(ResidentCursorError::MissingFrameGeometry);
        };
        // EventHandler::SelectCursor is a no-lifecycle-update hit test:
        // Blink waits for the next clean lifecycle when style, Layout or
        // PrePaint is not current.
        // A tree that is not clean yet says nothing about the cursor: the
        // key counts cursor changes (LayoutObject::StyleWillChange's
        // ScheduleCursorUpdate), so the last selection stays valid until
        // the clean tree reports one.
        let Some(key) = key else {
            return CursorUpdate::NotReady;
        };
        let proof = (key, (point.x().to_bits(), point.y().to_bits()));
        if !force && self.cursor_hit_test.get() == Some(proof) {
            return CursorUpdate::Coalesced;
        }
        self.cursor_hit_test.set(Some(proof));
        let Some(screen) = screen else {
            return CursorUpdate::Failed(ResidentCursorError::MissingHostCursorMetrics);
        };
        let location = HitTestLocation::FromPointF(point);
        let hit = FramePointerGeometry::new(host, None).HitTest(
            location.clone(),
            RequestType::kReadOnly as u32 | RequestType::kAllowChildFrameContent as u32,
        );
        let result = match hit {
            Ok(hit) => hit.result,
            Err(PointerGeometryError::NoLayout) => {
                self.cursor_hit_test.set(None);
                return CursorUpdate::NotReady;
            }
            Err(PointerGeometryError::Resident(error)) => {
                return CursorUpdate::Failed(ResidentCursorError::HitTest(error));
            }
            Err(PointerGeometryError::Detached | PointerGeometryError::MissingTextSettings) => {
                return CursorUpdate::Failed(ResidentCursorError::MissingFrameGeometry);
            }
        };
        // result.InnerNodeFrame()'s EventHandler selects the cursor; with no
        // node the local root's SelectAutoCursor picks the pointer.
        let Some(frame_source) = result
            .InnerNode()
            .and_then(|node| self.FrameOfNode(node))
            .and_then(|frame| self.Source(frame))
        else {
            self.hit_testing.SetCursor(crate::cursor::Cursor::default());
            return CursorUpdate::Updated;
        };
        match self.hit_testing.SelectAndSetCursorForHitTestResult(
            &frame_source.interaction,
            &location,
            &result,
            screen,
            image_failures,
        ) {
            Ok(_) => CursorUpdate::Updated,
            Err(ResidentCursorError::PrePaintNotReady) => {
                self.cursor_hit_test.set(None);
                CursorUpdate::NotReady
            }
            Err(error) => CursorUpdate::Failed(error),
        }
    }
}

/// One LocalFrame's EventHandler owners.
pub(crate) struct FrameEventHandling {
    /// EventHandler's retained state and the manager states it binds.
    pub(crate) source_input: ResidentCursorOwners,
    /// LocalFrame::GetPage()'s input controllers: the attaching unit's
    /// (`EventHandlingUnit::AttachFrame`); a frame not yet attached to a
    /// Page's unit keeps its own.
    page: RefCell<Rc<PageInputControllers>>,
    /// The frame's resident pointer geometry and scroll controls.
    pub(crate) pointer_binding: Rc<RefCell<Option<PointerInputBinding>>>,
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
    /// WebFrameWidgetImpl's keyboard state (suppressed char events, the
    /// edit-command context); the local root's is used for the widget.
    pub(crate) widget_keyboard: Rc<WidgetKeyboardState>,
    /// EventHandler's hover, cursor-update and active-interval timers
    /// (event_handler.cc:273-276,299-302), bound to the frame's task runner
    /// when its embedding binds.
    timers: RefCell<Option<Rc<EventHandlerTimers>>>,
    /// LocalFrame's EventHandler (local_frame.h event_handler_), constructed
    /// once over the frame's owners and replaced only with one of them (a
    /// new Document's timers or ScrollManager).
    handler: RefCell<Option<Rc<EventHandler>>>,
    /// EventHandler's managers (selection, mouse, keyboard, pointer with
    /// touch, gesture, gesture targeting), constructed once for the frame
    /// (event_handler.cc:269-302) and kept across EventHandler rebuilds.
    managers: RefCell<Option<EventHandlerManagers>>,
    /// The frame dispatcher's operations those members still run on, with
    /// their per-input failure sinks; constructed once with the members.
    operations: RefCell<Option<Rc<PageEventHandlerOperations>>>,
    /// EventHandler's LocalFrame (its `EventHandlerFrame` and
    /// `EventHandlerHitTest`), constructed once per frame Document and
    /// replaced only with one of its owners.
    local_frame: RefCell<Option<Rc<PageEventHandlerFrame>>>,
    /// The frame's EventHandler source, once the frame attached
    /// ([`AttachEventHandler`]; the frame's Interaction owns it).
    source: RefCell<std::rc::Weak<event_handler_binding::PageEventHandlerSource>>,
}

impl FrameEventHandling {
    pub(crate) fn new() -> Self {
        Self {
            source_input: Default::default(),
            page: Default::default(),
            pointer_binding: Rc::new(RefCell::new(None)),
            mouse_frame_geometry: Rc::new(RefCell::new(None)),
            layout_shift_tracker: RefCell::new(None),
            editing_state: RefCell::new(None),
            widget_cursor_control: Default::default(),
            widget_keyboard: Default::default(),
            timers: RefCell::new(None),
            handler: RefCell::new(None),
            managers: RefCell::new(None),
            operations: RefCell::new(None),
            local_frame: RefCell::new(None),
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
        self.page.borrow().clone()
    }

    /// Page::GetDragController().
    pub(crate) fn DragController(
        &self,
    ) -> Rc<interaction_default::core::page::drag_controller::DragController> {
        self.page.borrow().drag_controller.clone()
    }

    /// Page::GetAutoscrollController().
    pub(crate) fn AutoscrollController(
        &self,
    ) -> Rc<interaction_default::core::page::autoscroll_controller::AutoscrollControllerState> {
        self.page.borrow().autoscroll_controller.clone()
    }

    /// The Page's AutoscrollController host, once the embedding set it.
    pub(crate) fn AutoscrollServices(
        &self,
    ) -> Option<Rc<crate::event_handling_unit::mouse_autoscroll::PageMouseAutoscroll>> {
        self.page.borrow().autoscroll_services.borrow().clone()
    }

    /// The key DragController observes this frame's Document by
    /// (its ExecutionContextLifecycleObserver context, drag_controller.h):
    /// the frame's EventHandler identity.
    pub(crate) fn ExecutionContextKey(&self) -> usize {
        Rc::as_ptr(&self.source_input.pointer_frame.identity) as *const () as usize
    }

    /// The frame's LocalFrame over these owners: the one already
    /// constructed when they are the same, else a new one.
    pub(crate) fn LocalFrame(
        &self,
        owners: PageEventHandlerFrameOwners,
    ) -> Result<Rc<PageEventHandlerFrame>, RequiredEventHandlerPort> {
        if let Some(frame) = self.local_frame.borrow().as_ref() {
            if frame.IsConstructedWith(&owners) {
                return Ok(frame.clone());
            }
        }
        let frame = PageEventHandlerFrame::new(owners)?;
        *self.local_frame.borrow_mut() = Some(frame.clone());
        Ok(frame)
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
                attachment.host.clone(),
                frame,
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

    /// The frame's EventHandler managers, constructed on first use over the
    /// frame's retained manager states.
    pub(crate) fn Managers(&self, identity: &Rc<()>) -> EventHandlerManagers {
        self.managers
            .borrow_mut()
            .get_or_insert_with(|| {
                EventHandlerManagers::new(
                    identity.clone(),
                    EventHandlerManagerStates {
                        selection: self.source_input.SelectionController().clone(),
                        mouse: self.source_input.mouse.clone(),
                        keyboard: self.source_input.keyboard.clone(),
                        pointer: self.source_input.pointer.clone(),
                        touch: self.source_input.touch.clone(),
                        gesture: self.source_input.gesture.clone(),
                        drag_state: self.source_input.drag_target.clone(),
                    },
                )
            })
            .clone()
    }

    /// The frame dispatcher's operations for the members, constructed on
    /// first use.
    pub(crate) fn Operations(&self, identity: &Rc<()>) -> Rc<PageEventHandlerOperations> {
        self.operations
            .borrow_mut()
            .get_or_insert_with(|| {
                Rc::new(PageEventHandlerOperations::new(identity.clone()))
            })
            .clone()
    }

    /// LocalFrame::GetEventHandler(): the frame's EventHandler, once
    /// constructed.
    pub(crate) fn CurrentEventHandler(&self) -> Option<Rc<EventHandler>> {
        self.handler.borrow().clone()
    }

    /// The frame's EventHandler over these owners: the one already
    /// constructed when they are the same, else a new one sharing the
    /// frame's retained EventHandlerState.
    pub(crate) fn EventHandler(&self, members: EventHandlerMembers) -> Rc<EventHandler> {
        {
            let existing = self.handler.borrow();
            if let Some(handler) = existing.as_ref() {
                if handler.IsConstructedWith(&members) {
                    return handler.clone();
                }
            }
        }
        let handler = Rc::new(EventHandler::WithState(
            members,
            self.source_input.EventHandlerState(),
        ));
        *self.handler.borrow_mut() = Some(handler.clone());
        handler
    }
}

#[derive(Default)]
pub(crate) struct EventHandlingUnit {
    frames: RefCell<HashMap<InteractionFrameId, Rc<FrameEventHandling>>>,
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
    ) -> Self {
        Self {
            frames: Default::default(),
            page: Rc::new(PageInputControllers {
                drag_controller: Rc::new(interaction_default::core::page::drag_controller::DragController::new(preferences.drag)),
                preferences,
                ..Default::default()
            }),
            main_thread_event_queue: frame_aligned_input_queue::FrameAlignedInputQueue::ForWidget(
                input_clock,
                preferences.scroll,
            ),
        }
    }

    /// The widget's MainThreadEventQueue (WidgetInputHandlerManager::
    /// input_event_queue_); host input is admitted and dispatched through it.
    pub(crate) fn MainThreadEventQueue(&self) -> &frame_aligned_input_queue::FrameAlignedInputQueue {
        &self.main_thread_event_queue
    }

    /// LocalFrame::Init: the frame's EventHandler owners join the unit, and
    /// the frame's GetPage() is this unit's Page.
    pub(crate) fn AttachFrame(&self, frame: InteractionFrameId, handling: Rc<FrameEventHandling>) {
        *handling.page.borrow_mut() = self.page.clone();
        // WebViewImpl::ApplyWebPreferences (web_view_impl.cc:1884).
        // Install defaults for each new frame before receiving input.
        let input = &handling.source_input;
        let mut settings = input.frame_view.settings.get();
        settings.show_context_menu_on_mouse_up = self.page.preferences.context_menu_on_mouse_up;
        settings.touch_drag_on_short_press = self.page.preferences.touch_drag_on_short_press;
        settings.text_fragment_tap_opens_context_menu = self.page.preferences.text_fragment_tap_opens_context_menu;
        input.frame_view.settings.set(settings);
        input.mouse.SetInputPreferences(self.page.preferences);
        self.page
            .frames
            .borrow_mut()
            .insert(frame, Rc::downgrade(&handling));
        self.frames.borrow_mut().insert(frame, handling);
    }

    /// LocalFrame::Detach drops the frame's EventHandler owners; the
    /// destruction of its Document reaches DragController when DragController
    /// observes it (DragController::ContextDestroyed, drag_controller.cc).
    pub(crate) fn DetachFrame(&self, frame: InteractionFrameId) {
        let handling = self.frames.borrow_mut().remove(&frame);
        self.page.frames.borrow_mut().remove(&frame);
        if let Some(handling) = handling {
            let drag = handling.DragController();
            if drag.ObservesExecutionContext(handling.ExecutionContextKey()) {
                drag.ContextDestroyed();
            }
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
) -> Rc<event_handler_binding::PageEventHandlerSource> {
    let handling = &interaction.units.event_handling;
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
