//! ◆ EventHandlingUnit (`crates/interaction/README.md`, "Units"), step C8b:
//! each frame's EventHandler owners. Blink keeps them on LocalFrame
//! (`local_frame.h`: `event_handler_`, created in `LocalFrame::LocalFrame`,
//! local_frame.cc) and on its WebFrameWidgetImpl; here the unit keeps one
//! [`FrameEventHandling`] per attached frame, and the frame's turn scope
//! (`FrameUnits::event_handling`) shares it.
//!
//! Constructed once per frame: EventHandler's retained identity
//! (`EventHandlerState`), the manager states it binds (mouse, keyboard,
//! pointer, touch, gesture, selection, drag, autoscroll), its three
//! task-runner timers, EventHandler's manager members and the widget's
//! keyboard state. Each manager call takes the input's turn
//! (`event_handler_binding`); see the C8b row for what is left.
//!
//! The unit also holds the code that binds each input to the frame
//! (`event_handler_binding`, `event_handler_frame`) and the bodies of the
//! manager operations that still run on the frame's facade dispatcher
//! (`operations`, `keyboard_event_manager`, `mouse_focus`); each moves into
//! its core/input member once the dispatcher services it uses leave the
//! facade.

pub mod event_handler_binding;
pub mod event_handler_frame;
pub mod event_handler_services;
pub mod keyboard_event_manager;
pub mod mouse_autoscroll;
pub(crate) mod mouse_focus;
pub mod nonlocated_context_menu_coordinates;
pub mod frame_interfaces;
pub mod source_input_managers;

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
use crate::event_handling_unit::frame_interfaces::gesture_input::event_handler_managers::PageEventHandlerOperations;
use crate::core::input::event_handler_managers::EventHandlerManagerStates;
use crate::core::input::event_handler::{
    EventHandler, EventHandlerManagers, EventHandlerMembers, EventHandlerTaskRunner,
    EventHandlerTimers,
};
use crate::event_handling_unit::event_handler_frame::{
    PageEventHandlerFrame, PageEventHandlerFrameOwners, RequiredEventHandlerPort,
};
use crate::InteractionFrameId;

/// One LocalFrame's EventHandler owners.
pub(crate) struct FrameEventHandling {
    /// EventHandler's retained state and the manager states it binds.
    pub(crate) source_input: ResidentCursorOwners,
    /// The frame's resident pointer geometry and scroll controls.
    pub(crate) pointer_binding: Rc<RefCell<Option<PointerInputBinding>>>,
    pub(crate) pointer_input_error:
        Rc<RefCell<Option<crate::event_dispatcher::PointerInputError>>>,
    pub(crate) mouse_frame_geometry:
        Rc<RefCell<Option<crate::event_dispatcher::MouseFrameGeometryRef>>>,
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
}

impl FrameEventHandling {
    pub(crate) fn new() -> Self {
        Self {
            source_input: Default::default(),
            pointer_binding: Rc::new(RefCell::new(None)),
            pointer_input_error: Rc::new(RefCell::new(None)),
            mouse_frame_geometry: Rc::new(RefCell::new(None)),
            widget_cursor_control: Default::default(),
            widget_keyboard: Default::default(),
            timers: RefCell::new(None),
            handler: RefCell::new(None),
            managers: RefCell::new(None),
            operations: RefCell::new(None),
            local_frame: RefCell::new(None),
        }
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
                Rc::new(PageEventHandlerOperations::new(
                    identity.clone(),
                    &self.source_input,
                ))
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
}

impl EventHandlingUnit {
    /// LocalFrame::Init: the frame's EventHandler owners join the unit.
    pub(crate) fn AttachFrame(&self, frame: InteractionFrameId, handling: Rc<FrameEventHandling>) {
        self.frames.borrow_mut().insert(frame, handling);
    }

    /// LocalFrame::Detach drops the frame's EventHandler owners.
    pub(crate) fn DetachFrame(&self, frame: InteractionFrameId) {
        self.frames.borrow_mut().remove(&frame);
    }

    /// The attached frame's EventHandler owners.
    pub(crate) fn Frame(&self, frame: InteractionFrameId) -> Option<Rc<FrameEventHandling>> {
        self.frames.borrow().get(&frame).cloned()
    }
}
