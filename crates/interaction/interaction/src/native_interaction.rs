//! Page assembly for the translated interaction owners.
//!
//! This adapter deliberately has no hit-test, focus, editing, propagation, or
//! default-action algorithm. Page supplies the live source owners, including an
//! EventHandler constructed with its original manager factory. Clones retain
//! those owners; no mutable facade borrow survives a synchronous callback.
//!
//! The old `WithSelectionState` constructor is not sufficient for this path.
//! Page must assemble the EventHandler frame/factory, canonical DOM event
//! targets/path/default/listener ports, its DOM state owner and existing Editor,
//! then pass `InteractionAssembly` to `Interaction::new`.

use std::rc::Rc;

use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_input::base::time::time::TimeTicks;
use interaction_input::platform::widget::input::widget_base_input_handler::GetCoalescedWebPointerEventForTouch;
use interaction_input::public::common::input::web_input_event::WebInputEventPayload;
use interaction_input::public::common::input::web_input_event::{Type, WebInputEvent};
use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;
use interaction_input::public::common::input::web_mouse_wheel_event::WebMouseWheelEvent;
use interaction_input::public::common::input::web_pointer_event::TouchState;
use interaction_input::public::common::input::web_pointer_event::WebPointerEvent;
use interaction_input::public::common::input::web_pointer_properties::PointerType;

use crate::event_dispatch_unit::event::EventProjection;
use crate::frame_aligned_input_queue::BorrowedInputPacket;
use crate::input_event::{ConvertedWebInputEvent, InputEvent, WebInputConversionError};
use crate::interaction_contract::{InteractionOutputEmitter, InteractionResult};
use crate::core::frame::web_frame_widget_impl::FocusedPluginKeyboardState;
use crate::core::input::event_handler::{EventHandler, EventHandlerTurn};
use interaction_input::public::common::input::web_keyboard_event::WebKeyboardEvent;

/// An absent source path is an integration error, never a successful no-op.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InteractionPort {
    Wheel,
    InputMethod,
    Focus,
    FormSubmission,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InteractionError {
    SourceInput(String),
    MissingPort(InteractionPort),
    Conversion(WebInputConversionError),
    UnresolvedTarget(u64),
    /// Raw source input uses hit testing/focus/capture, not a host target hint.
    TargetedRawInput(u64),
    InvalidPacket(&'static str),
    DetachedFrame,
    LifecycleNotReady,
    InvalidFormSubmission(
        interaction_default::core::html::forms::html_form_element::RequestSubmitError,
    ),
}

impl std::fmt::Display for InteractionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SourceInput(message) => formatter.write_str(message),
            Self::MissingPort(port) => write!(formatter, "missing interaction port: {port:?}"),
            _ => write!(formatter, "{self:?}"),
        }
    }
}
impl std::error::Error for InteractionError {}

impl From<WebInputConversionError> for InteractionError {
    fn from(error: WebInputConversionError) -> Self {
        Self::Conversion(error)
    }
}

/// Raw input does not expose a DOM target or propagation flags. Do not infer
/// those facts from WebInputEventResult's handled/canceled disposition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InteractionInputResult {
    WebInput(WebInputEventResult),
    DOM(InteractionResult),
}

/// Widget ingress facts only. Coordinate transforms use the live FrameView;
/// NotifyInput includes the source queued-timestamp bookkeeping. These methods
/// must not run an alternative interaction/default-action implementation.
// Kept: embedder service (the WebFrameWidgetImpl / WidgetEventHandler facts
// the Page's widget implements, web_frame_widget_impl.cc:3459-3640).
pub trait InteractionHost {
    /// WidgetEventHandler suppresses detached mouse input and returns
    /// NotHandled for detached wheel/pointer input before entering a manager.
    fn HasRootView(&self) -> bool;
    fn HasLocalRoot(&self) -> bool;
    fn HandlePopupKeyEvent(
        &self,
        event: &WebKeyboardEvent,
    ) -> Result<Option<WebInputEventResult>, InteractionError>;
    fn PagePopupCopyPasteEnabled(&self) -> bool;
    fn FocusedPluginKeyboardState(&self) -> Result<FocusedPluginKeyboardState, InteractionError>;
    /// CurrentInputEvent is scoped to the synchronous ingress transaction,
    /// including listener reentry; the returned native guard restores nesting.
    fn EnterCurrentInputEvent(
        &self,
        event: &ConvertedWebInputEvent,
    ) -> Result<Box<dyn std::any::Any>, InteractionError>;
    fn InputTimestamp(&self, input: &InputEvent) -> Result<TimeTicks, InteractionError>;
    fn NotifyInput(&self, event: &dyn WebInputEventPayload) -> Result<(), InteractionError>;
    /// WidgetEventHandler's accessibility hover precedes its input switch.
    fn TouchAccessibilityHover(&self, event: &WebMouseEvent) -> Result<(), InteractionError>;
    fn TransformMouseEvent(&self, event: &WebMouseEvent)
        -> Result<WebMouseEvent, InteractionError>;
    fn TransformPointerEvent(
        &self,
        event: &WebPointerEvent,
    ) -> Result<WebPointerEvent, InteractionError>;
    fn TransformWheelEvent(
        &self,
        event: &WebMouseWheelEvent,
    ) -> Result<WebMouseWheelEvent, InteractionError>;
    fn TransformGestureEvent(
        &self,
        event: &crate::input_event::WebGestureEvent,
    ) -> Result<crate::input_event::WebGestureEvent, InteractionError>;
}

/// Node::DispatchEvent of an already created Blink Event at `target_owner`
/// (a Node or the Window) inside the caller's synchronous dispatch scope,
/// then reads the result from that same Event: its final target (Blink
/// keeps it unless dispatch retargeted it out of a shadow tree) and
/// defaultPrevented. WebAPI's EventTarget keeps listener registration and
/// selection.
pub(crate) fn DispatchWithPorts(
    projection: &EventProjection,
    target_owner: &EventTargetRef,
    dispatch: impl FnOnce(&EventProjection, &EventTargetRef) -> bool,
) -> Result<InteractionResult, InteractionError> {
    let event = projection.EventRef();
    event.borrow_mut().SetTarget(Some(target_owner.clone()));
    let propagation_stopped = dispatch(projection, target_owner);
    let (target_node_id, default_prevented) = {
        let owner = event.borrow();
        let base = owner.BaseEvent();
        (
            // The result names the target by its WebAPI host id.
            base.target()
                .as_ref()
                .and_then(crate::event_dispatch_unit::dom_event::HostTargetId),
            base.defaultPrevented(),
        )
    };
    Ok(InteractionResult {
        target_node_id,
        default_prevented,
        propagation_stopped,
        input_result: None,
    })
}

/// The DOM result of a host-only input the frame's EventDispatcher
/// dispatched (focus, composition, text input).
fn HostDispatchResult(
    result: crate::event_dispatch_unit::dispatcher::DispatchEventResult,
) -> InteractionResult {
    InteractionResult {
        target_node_id: result.target_node_id,
        default_prevented: result.default_prevented,
        propagation_stopped: result.propagation_stopped,
        input_result: None,
    }
}

/// All fields are existing live owners of the input's frame, bound for one
/// input by `event_handler_binding`.
pub(crate) struct InteractionAssembly<'scope> {
    pub handler: Rc<EventHandler>,
    /// The input's turn, which lends the frame's managers to the handler.
    pub turn: std::rc::Weak<dyn EventHandlerTurn<'scope> + 'scope>,
    pub host: Rc<dyn InteractionHost + 'scope>,
    /// The frame's EventDispatcher lent to this input: focus and IME
    /// (InputMethodController / Editor) host inputs dispatch through it.
    pub dispatcher: crate::event_dispatch_unit::dispatcher::EventDispatcher<'scope, 'scope>,
    pub output: InteractionOutputEmitter,
    pub completion: Rc<crate::event_handling_unit::event_handler_binding::Completion>,
    pub keyboard:
        Rc<crate::event_handling_unit::event_handler_binding::WidgetKeyboardBinding<'scope>>,
    pub wheel: Rc<crate::event_handling_unit::event_handler_binding::WheelInput<'scope>>,
}

pub(crate) struct Interaction<'scope> {
    owners: Rc<InteractionAssembly<'scope>>,
}

impl Clone for Interaction<'_> {
    fn clone(&self) -> Self {
        Self {
            owners: self.owners.clone(),
        }
    }
}

impl<'scope> Interaction<'scope> {
    pub fn new(assembly: InteractionAssembly<'scope>) -> Self {
        Self {
            owners: Rc::new(assembly),
        }
    }

    pub fn Dispatch(&self, input: &InputEvent) -> Result<InteractionInputResult, InteractionError> {
        self.DispatchInput(input, None)
    }

    /// Dispatches the queue's canonical packet. In particular, do not round-trip
    /// queued timestamps, dispatch type, transformed coordinates or predicted
    /// samples through the host-facing InputEvent projection.
    pub fn DispatchPacket(
        &self,
        input: &InputEvent,
        packet: BorrowedInputPacket<'_>,
    ) -> Result<InteractionInputResult, InteractionError> {
        self.DispatchInput(input, Some(packet))
    }

    fn DispatchInput(
        &self,
        input: &InputEvent,
        packet: Option<BorrowedInputPacket<'_>>,
    ) -> Result<InteractionInputResult, InteractionError> {
        let result = self.DispatchInputInternal(input, packet);
        self.owners.completion.Finish()?;
        result
    }

    fn DispatchInputInternal(
        &self,
        input: &InputEvent,
        packet: Option<BorrowedInputPacket<'_>>,
    ) -> Result<InteractionInputResult, InteractionError> {
        let owners = self.owners.as_ref();
        let turn = owners.turn.upgrade().ok_or(InteractionError::DetachedFrame)?;
        match input {
            InputEvent::Focus(event) => {
                return Ok(InteractionInputResult::DOM(HostDispatchResult(
                    owners.dispatcher.DispatchHostFocus(event),
                )));
            }
            InputEvent::Composition(event) => {
                return Ok(InteractionInputResult::DOM(HostDispatchResult(
                    owners.dispatcher.DispatchHostComposition(event),
                )));
            }
            InputEvent::TextInput(event) => {
                return Ok(InteractionInputResult::DOM(HostDispatchResult(
                    owners.dispatcher.DispatchHostTextInput(event),
                )));
            }
            _ => {}
        }
        let target = match input {
            InputEvent::Mouse(event) => event.target_node_id,
            InputEvent::Pointer(event) => event.target_node_id,
            InputEvent::Touch(_) | InputEvent::Gesture(_) => None,
            InputEvent::Wheel(event) => event.target_node_id,
            InputEvent::Key(event) => event.target_node_id,
            _ => unreachable!("host-only inputs returned above"),
        };
        if let Some(target) = target {
            return Err(InteractionError::TargetedRawInput(target));
        }
        let converted = if let Some(packet) = packet {
            ConvertedPacket(input, packet)?
        } else {
            input.ToWebEvent(owners.host.InputTimestamp(input)?)?
        };
        let timestamp = ConvertedTimestamp(&converted);
        let _current_input = owners.host.EnterCurrentInputEvent(&converted)?;
        let result = match converted {
            ConvertedWebInputEvent::Gesture(event) => {
                owners.host.NotifyInput(&event)?;
                let event = owners.host.TransformGestureEvent(&event)?;
                if event.IsScrollEvent() {
                    return Err(InteractionError::SourceInput(
                        "gesture scroll requires compositor routing".into(),
                    ));
                }
                owners.handler.HandleGestureEvent(&*turn, &event)
            }
            ConvertedWebInputEvent::Mouse(event) => {
                owners.host.NotifyInput(&event)?;
                if event.GetModifiers() & WebInputEvent::kIsTouchAccessibility != 0 {
                    owners.host.TouchAccessibilityHover(&event)?;
                }
                // widget_event_handler.cc:57-143 has no mouse-enter branch.
                if event.GetType() == Type::kMouseEnter {
                    return Ok(InteractionInputResult::WebInput(
                        WebInputEventResult::kNotHandled,
                    ));
                }
                if !owners.host.HasRootView() {
                    return Ok(InteractionInputResult::WebInput(
                        WebInputEventResult::kHandledSuppressed,
                    ));
                }
                // WidgetEventHandler::HandleMouseDown cc:179-188 runs this
                // cancellation before the FrameView coordinate transform.
                if event.GetType() == Type::kMouseDown
                    && crate::core::input::widget_event_handler::IsDoubleAltClick(&event)
                {
                    owners.handler.CancelDelayedNavigationTask();
                }
                let event = owners.host.TransformMouseEvent(&event)?;
                match event.GetType() {
                    Type::kContextMenu => owners.handler.SendContextMenuEvent(&*turn, &event, None),
                    Type::kMouseDown => {
                        owners.handler.HandleMousePressEvent(&*turn, &event);
                        WebInputEventResult::kHandledSystem
                    }
                    Type::kMouseUp => owners.handler.HandleMouseReleaseEvent(&*turn, &event),
                    Type::kMouseMove => {
                        let coalesced = MouseSamples(packet, true, owners.host.as_ref())?;
                        let predicted = MouseSamples(packet, false, owners.host.as_ref())?;
                        owners
                            .handler
                            .HandleMouseMoveEvent(&*turn, &event, &coalesced, &predicted);
                        WebInputEventResult::kHandledSystem
                    }
                    Type::kMouseLeave => {
                        owners.handler.HandleMouseLeaveEvent(&*turn, &event);
                        WebInputEventResult::kHandledSystem
                    }
                    _ => unreachable!("mouse adapter only produces the checked source types"),
                }
            }
            ConvertedWebInputEvent::Pointer(event) => {
                owners.host.NotifyInput(&event)?;
                if !owners.host.HasRootView() {
                    return Ok(InteractionInputResult::WebInput(
                        WebInputEventResult::kNotHandled,
                    ));
                }
                let event = owners.host.TransformPointerEvent(&event)?;
                let InputEvent::Pointer(host) = input else {
                    unreachable!()
                };
                let convert = |sample: &crate::input_event::PointerEvent| {
                    owners
                        .host
                        .TransformPointerEvent(&sample.ToWebEvent(timestamp)?)
                };
                let coalesced = if packet.is_some() {
                    PointerSamples(packet, true, owners.host.as_ref())?
                } else {
                    host.coalesced
                        .iter()
                        .map(convert)
                        .collect::<Result<Vec<_>, _>>()?
                };
                let predicted = if packet.is_some() {
                    PointerSamples(packet, false, owners.host.as_ref())?
                } else {
                    host.predicted
                        .iter()
                        .map(convert)
                        .collect::<Result<Vec<_>, _>>()?
                };
                owners
                    .handler
                    .HandlePointerEvent(&*turn, &event, &coalesced, &predicted)
            }
            ConvertedWebInputEvent::Touch(event) => {
                // WidgetBaseInputHandler.cc:199-233. Touch packets do not enter
                // WidgetEventHandler or masquerade as compatibility mouse input.
                if event.GetType() == Type::kTouchScrollStarted {
                    let mut pointer = WebPointerEvent::CreatePointerCausesUaActionEvent(
                        PointerType::kUnknown,
                        event.TimeStamp(),
                    );
                    pointer.SetQueuedTimeStamp(event.QueuedTimeStamp());
                    owners.host.NotifyInput(&pointer)?;
                    if !owners.host.HasRootView() {
                        return Ok(InteractionInputResult::WebInput(
                            WebInputEventResult::kNotHandled,
                        ));
                    }
                    owners.handler.HandlePointerEvent(&*turn, &pointer, &[], &[])
                } else {
                    let InputEvent::Touch(host) = input else {
                        unreachable!()
                    };
                    let convert = |sample: &crate::input_event::TouchEvent| -> Result<Box<dyn WebInputEventPayload>, InteractionError> {
                        Ok(Box::new(sample.ToWebEvent(timestamp)?))
                    };
                    let coalesced = if let Some(packet) = packet {
                        packet
                            .CoalescedEvents()
                            .map(WebInputEventPayload::Clone)
                            .collect()
                    } else if host.coalesced.is_empty() {
                        vec![Box::new(event.clone()) as Box<dyn WebInputEventPayload>]
                    } else {
                        host.coalesced
                            .iter()
                            .map(convert)
                            .collect::<Result<Vec<_>, _>>()?
                    };
                    let predicted = if let Some(packet) = packet {
                        packet
                            .PredictedEvents()
                            .map(WebInputEventPayload::Clone)
                            .collect()
                    } else {
                        host.predicted
                            .iter()
                            .map(convert)
                            .collect::<Result<Vec<_>, _>>()?
                    };
                    for point in &event.touches[..event.touches_length] {
                        if point.state == TouchState::kStateStationary {
                            continue;
                        }
                        let mut pointer = WebPointerEvent::FromTouch(&event, point);
                        pointer.SetQueuedTimeStamp(event.QueuedTimeStamp());
                        let packet = GetCoalescedWebPointerEventForTouch(
                            &pointer,
                            &coalesced,
                            &predicted,
                            &(),
                        );
                        let convert_pointer = |payload: &Box<dyn WebInputEventPayload>| {
                            owners.host.TransformPointerEvent(
                                payload
                                    .AsAny()
                                    .downcast_ref::<WebPointerEvent>()
                                    .expect("pointer sample"),
                            )
                        };
                        let coalesced = packet
                            .GetCoalescedEventsPointers()
                            .iter()
                            .map(convert_pointer)
                            .collect::<Result<Vec<_>, _>>()?;
                        let predicted = packet
                            .GetPredictedEventsPointers()
                            .iter()
                            .map(convert_pointer)
                            .collect::<Result<Vec<_>, _>>()?;
                        owners.host.NotifyInput(&pointer)?;
                        if !owners.host.HasRootView() {
                            return Ok(InteractionInputResult::WebInput(
                                WebInputEventResult::kNotHandled,
                            ));
                        }
                        let pointer = owners.host.TransformPointerEvent(&pointer)?;
                        owners
                            .handler
                            .HandlePointerEvent(&*turn, &pointer, &coalesced, &predicted);
                    }
                    owners.handler.DispatchBufferedTouchEvents(&*turn, )
                }
            }
            ConvertedWebInputEvent::Keyboard(event) => {
                owners.host.NotifyInput(&event)?;
                owners.keyboard.HandleKeyboardEvent(&event)?
            }
            ConvertedWebInputEvent::Wheel(event) => {
                let wheel = &owners.wheel;
                owners.host.NotifyInput(&event)?;
                if !owners.host.HasRootView() {
                    return Ok(InteractionInputResult::WebInput(
                        WebInputEventResult::kNotHandled,
                    ));
                }
                let event = owners.host.TransformWheelEvent(&event)?;
                let InputEvent::Wheel(host_event) = input else {
                    unreachable!()
                };
                wheel.HandleWheelEvent(&event, host_event)?
            }
        };
        Ok(InteractionInputResult::WebInput(result))
    }
}

pub(crate) fn ConvertedPacket(
    input: &InputEvent,
    packet: BorrowedInputPacket<'_>,
) -> Result<ConvertedWebInputEvent, InteractionError> {
    let payload = packet.Event().AsAny();
    let invalid = || InteractionError::InvalidPacket("host input and canonical payload disagree");
    Ok(match input {
        InputEvent::Mouse(_) => ConvertedWebInputEvent::Mouse(payload.downcast_ref::<WebMouseEvent>().ok_or_else(invalid)?.clone()),
        InputEvent::Pointer(_) => ConvertedWebInputEvent::Pointer(payload.downcast_ref::<WebPointerEvent>().ok_or_else(invalid)?.clone()),
        InputEvent::Touch(_) => ConvertedWebInputEvent::Touch(payload.downcast_ref::<interaction_input::public::common::input::web_touch_event::WebTouchEvent>().ok_or_else(invalid)?.clone()),
        InputEvent::Gesture(_) => ConvertedWebInputEvent::Gesture(payload.downcast_ref::<crate::input_event::WebGestureEvent>().ok_or_else(invalid)?.clone()),
        InputEvent::Wheel(_) => ConvertedWebInputEvent::Wheel(payload.downcast_ref::<WebMouseWheelEvent>().ok_or_else(invalid)?.clone()),
        InputEvent::Key(_) => ConvertedWebInputEvent::Keyboard(payload.downcast_ref::<interaction_input::public::common::input::web_keyboard_event::WebKeyboardEvent>().ok_or_else(invalid)?.clone()),
        _ => return Err(InteractionError::InvalidPacket("host-only input has no raw packet")),
    })
}

fn ConvertedTimestamp(event: &ConvertedWebInputEvent) -> TimeTicks {
    match event {
        ConvertedWebInputEvent::Mouse(event) => event.TimeStamp(),
        ConvertedWebInputEvent::Pointer(event) => event.TimeStamp(),
        ConvertedWebInputEvent::Touch(event) => event.TimeStamp(),
        ConvertedWebInputEvent::Gesture(event) => event.TimeStamp(),
        ConvertedWebInputEvent::Wheel(event) => event.TimeStamp(),
        ConvertedWebInputEvent::Keyboard(event) => event.TimeStamp(),
    }
}

fn PacketSamples<'a>(
    packet: Option<BorrowedInputPacket<'a>>,
    coalesced: bool,
) -> Vec<&'a dyn WebInputEventPayload> {
    packet.map_or_else(Vec::new, |packet| {
        if coalesced {
            packet.CoalescedEvents().collect()
        } else {
            packet.PredictedEvents().collect()
        }
    })
}

fn MouseSamples(
    packet: Option<BorrowedInputPacket<'_>>,
    coalesced: bool,
    host: &dyn InteractionHost,
) -> Result<Vec<WebMouseEvent>, InteractionError> {
    PacketSamples(packet, coalesced)
        .into_iter()
        .map(|payload| {
            host.TransformMouseEvent(
                payload
                    .AsAny()
                    .downcast_ref::<WebMouseEvent>()
                    .ok_or(InteractionError::InvalidPacket("mouse sample"))?,
            )
        })
        .collect()
}

fn PointerSamples(
    packet: Option<BorrowedInputPacket<'_>>,
    coalesced: bool,
    host: &dyn InteractionHost,
) -> Result<Vec<WebPointerEvent>, InteractionError> {
    PacketSamples(packet, coalesced)
        .into_iter()
        .map(|payload| {
            host.TransformPointerEvent(
                payload
                    .AsAny()
                    .downcast_ref::<WebPointerEvent>()
                    .ok_or(InteractionError::InvalidPacket("pointer sample"))?,
            )
        })
        .collect()
}
