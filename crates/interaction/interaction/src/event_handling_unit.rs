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
pub(crate) use interaction_event_handling::event_handling_unit::page_chrome_client;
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
/// The source-generated fling wheel's host routing sidecar.
pub use interaction_input::host::generated_fling_input;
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
    EventHandler, EventHandlerManagers, EventHandlerMembers, EventHandlerTaskRunner,
    EventHandlerTimers,
};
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
pub struct PageInputControllers {
    /// Page::GetDragController() (drag_controller.h).
    pub drag_controller: Rc<interaction_default::core::page::drag_controller::DragController>,
    /// Page::GetAutoscrollController() (autoscroll_controller.h); its
    /// algorithms borrow the calling frame's services
    /// (`AutoscrollController::WithState`).
    pub autoscroll_controller:
        Rc<interaction_default::core::page::autoscroll_controller::AutoscrollControllerState>,
    /// The embedding's AutoscrollController host (ChromeClient's autoscroll
    /// and cursor notifications, ScrollManager's stop), set once by the
    /// embedding when the Page's first frame binds its scroll owners.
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

    /// ChromeClient::SetCursorOverridden.
    pub fn SetCursorOverridden(&self, overridden: bool) {
        self.cursor_overridden.set(overridden);
    }

    /// Whether the middle-click autoscroll's cursor overrides EventHandler's.
    pub fn CursorOverridden(&self) -> bool {
        self.cursor_overridden.get()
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
    /// and the embedder's drop / drag services, once both are bound.
    pub(crate) mouse_frame_geometry:
        Rc<RefCell<Option<crate::event_dispatcher::MouseFrameGeometryRef>>>,
    /// The embedder's drop / drag services (`InteractionBinding::
    /// MouseFrameGeometry`).
    pub(crate) mouse_frame_embedder:
        RefCell<Option<Rc<dyn crate::event_dispatcher::MouseFrameGeometry>>>,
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
    /// new Document's timers, ScrollManager or EventHandlerRegistry).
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
    /// The frame's EventHandler source, once its embedding bound it
    /// (`Interaction::SetEventHandlerEmbedding`, which owns it).
    source: RefCell<std::rc::Weak<event_handler_binding::PageEventHandlerSource>>,
}

impl FrameEventHandling {
    pub(crate) fn new() -> Self {
        Self {
            source_input: Default::default(),
            page: Default::default(),
            pointer_binding: Rc::new(RefCell::new(None)),
            mouse_frame_geometry: Rc::new(RefCell::new(None)),
            mouse_frame_embedder: RefCell::new(None),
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

    /// `Interaction::SetEventHandlerEmbedding` bound the frame's source.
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

    /// LocalFrame::GetTaskRunner(TaskType::kUserInteraction) became
    /// available: construct EventHandler's timers over it, once.
    pub(crate) fn BindTimers(&self, task_runner: Rc<dyn EventHandlerTaskRunner>) {
        let state = self.source_input.EventHandlerState();
        let timers = EventHandlerTimers::new(
            task_runner,
            &state,
            &self.source_input.pointer_frame.identity,
        );
        *self.timers.borrow_mut() = Some(Rc::new(timers));
    }

    pub(crate) fn Timers(&self) -> Option<Rc<EventHandlerTimers>> {
        self.timers.borrow().clone()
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
                        selection: self.source_input.selection.clone(),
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
pub struct EventHandlingUnit {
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
    pub fn new(input_clock: std::sync::Arc<dyn host_event_clock::HostInputClock>) -> Self {
        Self {
            frames: Default::default(),
            page: Default::default(),
            main_thread_event_queue: frame_aligned_input_queue::FrameAlignedInputQueue::new(
                input_clock,
            ),
        }
    }

    /// A Document committed into the same widget: the widget keeps its
    /// MainThreadEventQueue (the commit advances its document generation,
    /// `ResetGestureDetectionForDocumentCommit`).
    pub fn ForWidgetOf(previous: &EventHandlingUnit) -> Self {
        Self {
            frames: Default::default(),
            page: Default::default(),
            main_thread_event_queue: previous.main_thread_event_queue.clone(),
        }
    }

    /// The widget's MainThreadEventQueue (WidgetInputHandlerManager::
    /// input_event_queue_); host input is admitted and dispatched through it.
    pub fn MainThreadEventQueue(&self) -> &frame_aligned_input_queue::FrameAlignedInputQueue {
        &self.main_thread_event_queue
    }

    /// LocalFrame::Init: the frame's EventHandler owners join the unit, and
    /// the frame's GetPage() is this unit's Page.
    pub(crate) fn AttachFrame(&self, frame: InteractionFrameId, handling: Rc<FrameEventHandling>) {
        *handling.page.borrow_mut() = self.page.clone();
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
    pub fn Page(&self) -> &Rc<PageInputControllers> {
        &self.page
    }

    /// The attached frame's EventHandler owners.
    pub(crate) fn Frame(&self, frame: InteractionFrameId) -> Option<Rc<FrameEventHandling>> {
        self.frames.borrow().get(&frame).cloned()
    }
}
