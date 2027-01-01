//! The full widget's LocalFrame binding (local_frame.h event_handler_,
//! event_handler.cc:269-302). Manager state survives a viewport replacement.
//! Each input keeps the LocalFrame it entered until its default actions finish.

use super::{
    PageEventHandlerFrame, PageEventHandlerHitTest, PageEventHandlerSource,
    RequiredEventHandlerPort,
};
use crate::core::input::event_handler::{
    EventHandler, EventHandlerFrame, EventHandlerManagers, EventHandlerMembers, EventHandlerTimers,
};
use crate::core::input::pointer_event_manager::PointerEventManagerState;
use crate::engine::components::FrameScrollInput;
use crate::event_dispatch_unit::dom_event::DomEventTargets;
use crate::event_handling_unit::event_handler_frame::PageEventHandlerFrameOwners;
use crate::event_handling_unit::event_handler_operations::PageEventHandlerOperations;
use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

pub(crate) struct FrameHandlerInput<'a> {
    pub(super) source: &'a PageEventHandlerSource,
    pub(super) scroll: &'a FrameScrollInput,
    pub(super) timers: Rc<EventHandlerTimers>,
    pub(super) targets: Rc<DomEventTargets>,
    pub(super) hit: PageEventHandlerHitTest,
}

/// These two owners live through listener reentry. The dispatcher borrows
/// the frame and reports manager failures after the turn completes.
pub(crate) struct FrameHandlerBinding {
    pub(super) frame: Rc<PageEventHandlerFrame>,
    pub(super) operations: Rc<PageEventHandlerOperations>,
}

// Kept: the full widget supplies LocalFrame::GetEventHandler, independently
// of DOM dispatch and the wheel-only widget (local_frame.h event_handler_).
pub(crate) trait IFrameEventHandler {
    fn Bind(
        &self,
        input: FrameHandlerInput<'_>,
    ) -> Result<FrameHandlerBinding, RequiredEventHandlerPort>;
    fn PointerState(&self) -> Option<&PointerEventManagerState>;
    fn ClearPointerAndGestureState(&self);
    fn ScheduleHoverStateUpdate(&self);
}

#[derive(Default)]
pub(crate) struct FrameEventHandler {
    managers: OnceCell<EventHandlerManagers>,
    operations: OnceCell<Rc<PageEventHandlerOperations>>,
    frame: RefCell<Option<Rc<PageEventHandlerFrame>>>,
}

impl IFrameEventHandler for FrameEventHandler {
    fn Bind(
        &self,
        input: FrameHandlerInput<'_>,
    ) -> Result<FrameHandlerBinding, RequiredEventHandlerPort> {
        let source = input.source;
        let units = &source.interaction.units;
        let handling = &units.event_handling;
        let owners = &handling.source_input;
        let identity = &owners.pointer_frame.identity;
        let managers = self.managers.get_or_init(|| {
            EventHandlerManagers::new(
                identity.clone(),
                owners.SelectionController().clone(),
                owners.mouse.clone(),
                owners.keyboard.clone(),
            )
        });
        let members = EventHandlerMembers {
            frame_identity: identity.clone(),
            timers: input.timers,
            scroll_manager: input.scroll.ScrollManager(),
            scroll_routing: input.scroll.Routing().clone(),
            managers,
        };
        let current = self.frame.borrow();
        let handler = match current.as_ref() {
            Some(frame) if frame.GetEventHandler().IsConstructedWith(&members) => frame.Handler(),
            _ => Rc::new(EventHandler::WithState(members, owners.EventHandlerState())),
        };
        let next = PageEventHandlerFrameOwners {
            chrome: source.chrome.clone(),
            document: source.document.clone(),
            targets: input.targets,
            hit: input.hit,
            handler,
            event_handler_registry: source.event_handler_registry.clone(),
            mouse: owners.mouse.clone(),
            page: handling.Page(),
            output: units.output.borrow().clone(),
        };
        let frame = match current.as_ref() {
            Some(frame) if frame.IsConstructedWith(&next) => frame.clone(),
            _ => {
                drop(current);
                let frame = PageEventHandlerFrame::new(next)?;
                self.frame.replace(Some(frame.clone()));
                frame
            }
        };
        let operations = self
            .operations
            .get_or_init(|| Rc::new(PageEventHandlerOperations::new(identity.clone())));
        Ok(FrameHandlerBinding {
            frame,
            operations: operations.clone(),
        })
    }

    fn PointerState(&self) -> Option<&PointerEventManagerState> {
        Some(self.managers.get()?.PointerState())
    }

    fn ClearPointerAndGestureState(&self) {
        if let Some(managers) = self.managers.get() {
            managers.ClearPointerAndGestureState();
        }
    }

    fn ScheduleHoverStateUpdate(&self) {
        let handler = self.frame.borrow().as_ref().map(|frame| frame.Handler());
        if let Some(handler) = handler {
            handler.ScheduleHoverStateUpdate();
        }
    }
}
