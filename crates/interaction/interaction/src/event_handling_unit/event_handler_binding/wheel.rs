//! WebFrameWidgetImpl::HandleInputEvent -> EventHandler::HandleWheelEvent
//! (event_handler.cc:1671-1674). A wheel turn only borrows the widget view,
//! the frame's retained wheel manager and the listener scope. It doesn't
//! construct the gesture, keyboard, drag or editor bindings.
use super::{DispatchEventResult, PageEventHandlerFrameDomain, PageEventHandlerSource};
mod frame;

use crate::event_dispatcher::EventTargetRef;
use crate::event_handling_unit::event_handler_frame::PageEventHandlerSubframe;
use crate::frame::Interaction;
use crate::input_event::ConvertedWebInputEvent;
use crate::input_events::{BorrowedInputPacket, InputEvent, OwnedInputPacket};
use crate::interaction_contract::{InteractionDocument, InteractionResult};
use crate::native_interaction::{
    ConvertedPacket, EnterCurrentInputEvent, InteractionError, WidgetInputView,
};
use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_event_handling::{
    core::events::web_input_event_conversion::TransformWebMouseWheelEvent, IWheelInputEngine,
};
use interaction_input::public::common::input::web_mouse_wheel_event::WebMouseWheelEvent;
use interaction_scrolling::core::input::event_handler::EventHandlerScrollRouting;
use std::{cell::Cell, rc::Rc};

pub(crate) fn DispatchWheel(
    engine: &dyn IWheelInputEngine,
    frame: &Interaction<'_>,
    document: &InteractionDocument,
    input: &InputEvent,
    packet: Option<BorrowedInputPacket<'_>>,
) -> Result<InteractionResult, InteractionError> {
    let InputEvent::Wheel(wheel) = input else {
        return Ok(InteractionResult::default());
    };
    if let Some(target) = wheel.target_node_id {
        return Err(InteractionError::TargetedRawInput(target));
    }
    let source = frame
        .units
        .event_handling
        .Source()
        .ok_or(InteractionError::DetachedFrame)?;
    if !Rc::ptr_eq(&source.document, document) {
        return Err(InteractionError::DetachedFrame);
    }
    let domain = source.Domain()?;
    let root = domain.LocalFrameRootIdentity();
    let widget_source = if Rc::ptr_eq(&source.Identity(), &root) {
        source.clone()
    } else {
        domain
            .SourceOf(&root)
            .ok_or(InteractionError::DetachedFrame)?
    };
    let widget = WidgetInputView::new(frame.FrameHost().ok_or(InteractionError::DetachedFrame)?);
    let _handling = frame
        .units
        .event_handling
        .source_input
        .pointer_frame
        .EnterHandlingInputEvent();
    // Keep the canonical packet's original timing, dispatch type and scale.
    // Only immediate input needs to be admitted into a packet here.
    let immediate;
    let packet = match packet {
        Some(packet) => packet,
        None => {
            immediate = OwnedInputPacket::FromInput(
                input,
                widget_source.InputTimestamp(input)?,
                domain.InputWidgetScale(),
            )?;
            immediate.Borrow()
        }
    };
    let ConvertedWebInputEvent::Wheel(mut event) = ConvertedPacket(input, packet)? else {
        return Err(InteractionError::InvalidPacket("expected a wheel packet"));
    };
    event.event_action = WebMouseWheelEvent::GetPlatformSpecificDefaultEventAction(
        &event,
        widget_source
            .interaction
            .units
            .event_handling
            .Page()
            .preferences
            .scroll
            .handle_wheel_modifiers,
    );
    // CurrentInputEvent retains the untransformed widget event across reentry.
    let _current = EnterCurrentInputEvent(ConvertedWebInputEvent::Wheel(event.clone()));
    widget_source.NotifyInput(&event);
    let turn = WheelTurn {
        engine,
        frame,
        result: Rc::new(Cell::new(DispatchEventResult::default())),
        error: Cell::new(None),
    };
    // widget_event_handler.cc:84-88,199-205. Read the view once and
    // transform the owned event once before descending into child frames.
    let input_result = match widget.RootConversionView() {
        Ok(view) => {
            let event = TransformWebMouseWheelEvent(Some(&view), event);
            turn.Handle(&source, &domain, &event)?
        }
        Err(InteractionError::DetachedFrame) => WebInputEventResult::kNotHandled,
        Err(error) => return Err(error),
    };
    if let Some(error) = turn.error.take() {
        return Err(error);
    }
    let result = turn.result.get();
    Ok(InteractionResult {
        target_node_id: result.target_node_id,
        default_prevented: result.default_prevented,
        propagation_stopped: result.propagation_stopped,
        input_result: Some(input_result),
    })
}

/// The same DOM dispatch result follows a wheel through local child frames.
/// MouseWheelEventManager owns the latch between packets.
struct WheelTurn<'call, 'listener> {
    engine: &'call dyn IWheelInputEngine,
    frame: &'call Interaction<'listener>,
    result: Rc<Cell<DispatchEventResult>>,
    error: Cell<Option<InteractionError>>,
}

impl WheelTurn<'_, '_> {
    fn Handle(
        &self,
        source: &PageEventHandlerSource,
        domain: &PageEventHandlerFrameDomain,
        event: &WebMouseWheelEvent,
    ) -> Result<WebInputEventResult, InteractionError> {
        let stage = source
            .interaction
            .WithOptionalScopedListeners(self.frame.listeners.borrow().clone());
        let routing = stage
            .units
            .scrolling
            .native_wheel
            .borrow()
            .clone()
            .ok_or_else(|| {
                InteractionError::SourceInput("MouseWheelEventManager is not bound".into())
            })?;
        let _handling = stage
            .units
            .event_handling
            .source_input
            .pointer_frame
            .EnterHandlingInputEvent();
        let _state = stage.ExitGuard();
        let dispatcher = stage.DispatcherForInput(
            &source.document,
            self.frame.ScriptInvocation(),
            self.result.clone(),
        );
        frame::Handle(
            self.engine,
            &dispatcher,
            &routing,
            event,
            &|target, event| self.Subframe(&source.document, domain, &routing, target, event),
        )
    }

    // mouse_wheel_event_manager.cc:81-85,167-171. A child without its
    // LayoutView hasn't latched a target and can't handle this packet.
    fn Subframe(
        &self,
        document: &InteractionDocument,
        domain: &PageEventHandlerFrameDomain,
        parent: &Rc<EventHandlerScrollRouting>,
        target: &EventTargetRef,
        event: &WebMouseWheelEvent,
    ) -> Option<WebInputEventResult> {
        let node = {
            let owner = document.borrow();
            let doc = owner.GetDocument();
            doc.NodeHandle(target.ToNode()?.Index(doc)?)
        };
        let PageEventHandlerSubframe::Local(identity) = domain.SubframeForNode(&node) else {
            return None;
        };
        let unhandled = WebInputEventResult::kNotHandled;
        let Some(child) = domain.SourceOf(&identity) else {
            return Some(unhandled);
        };
        let scrolling = &child.interaction.units.scrolling;
        if scrolling.native_scroll.borrow().is_none() {
            return Some(unhandled);
        }
        let Some(routing) = scrolling.native_wheel.borrow().clone() else {
            return Some(unhandled);
        };
        parent.LatchWheelChild(&routing);
        let result = child
            .Domain()
            .and_then(|domain| self.Handle(&child, &domain, event));
        Some(result.unwrap_or_else(|error| {
            self.error.set(self.error.take().or(Some(error)));
            unhandled
        }))
    }
}
