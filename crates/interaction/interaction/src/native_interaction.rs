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
use interaction_input::public::common::input::web_pointer_properties::Button as MouseButton;

use crate::event_dispatch_unit::event::EventProjection;
use crate::frame_aligned_input_queue::BorrowedInputPacket;
use crate::input_event::{ConvertedWebInputEvent, InputEvent, WebInputConversionError};
use crate::interaction_contract::InteractionResult;
use crate::core::input::event_handler::{EventHandler, EventHandlerTurn};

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


thread_local! {
    /// WebFrameWidgetImpl's CurrentInputEvent: widget-thread state, scoped to
    /// the synchronous ingress transaction including listener reentry.
    static CURRENT_INPUT: std::cell::RefCell<Option<ConvertedWebInputEvent>> =
        const { std::cell::RefCell::new(None) };
}

/// CurrentInputEvent::Scope (web_frame_widget_impl.cc): restores the
/// enclosing input when the nested ingress returns.
pub(crate) struct CurrentInputScope(Option<ConvertedWebInputEvent>);
impl Drop for CurrentInputScope {
    fn drop(&mut self) {
        CURRENT_INPUT.with(|current| *current.borrow_mut() = self.0.take());
    }
}

/// Enters `event` as the widget's CurrentInputEvent for the ingress
/// transaction.
pub(crate) fn EnterCurrentInputEvent(event: &ConvertedWebInputEvent) -> CurrentInputScope {
    CurrentInputScope(CURRENT_INPUT.with(|current| current.replace(Some(event.clone()))))
}

/// WebFrameWidgetImpl::CurrentInputEvent::Get: the input the widget is
/// dispatching on this sequence, if any (navigation policy, tooltips and
/// the input start time read it).
pub fn WithCurrentInputEvent<T>(read: impl FnOnce(Option<&ConvertedWebInputEvent>) -> T) -> T {
    CURRENT_INPUT.with(|current| read(current.borrow().as_ref()))
}

/// The local root's LocalFrameView as widget ingress reads it: its presence
/// and the WebInputEvent transforms into root-frame coordinates
/// (widget_event_handler.cc:20-54, web_input_event_conversion.cc,
/// web_frame_widget_impl.cc:3507-3509), read from the local root's
/// `FrameView`.
pub(crate) struct WidgetInputView {
    /// The input's frame and its tree's FrameHost (the local root is the
    /// tree's root).
    pub(crate) host: crate::frame_host::FrameHostBinding,
}

impl WidgetInputView {
    pub(crate) fn new(host: crate::frame_host::FrameHostBinding) -> Self {
        Self { host }
    }
    /// The local root's view for one read.
    fn RootView<T>(
        &self,
        read: impl FnOnce(&interaction_hit_testing::frame::FrameView<'_>) -> T,
    ) -> Option<T> {
        let root = self.host.host.Root();
        (*self.host.host).ReadFrameView(root, read).ok()
    }
    /// WidgetEventHandler suppresses detached mouse input and returns
    /// NotHandled for detached wheel/pointer input before entering a manager:
    /// the local root has a LocalFrameView.
    pub(crate) fn HasRootView(&self) -> bool {
        self.RootView(|_| ()).is_some()
    }
    /// WebFrameWidgetImpl::LocalRoot is attached.
    pub(crate) fn HasLocalRoot(&self) -> bool {
        self.RootView(|view| view.IsAttached()).unwrap_or(false)
    }
    /// LocalFrameView's input conversion facts of the local root: its
    /// InputEventsScaleFactor; it has no active VisualViewport offset or
    /// elastic overscroll.
    fn RootConversionView(
        &self,
    ) -> Result<
        interaction_event_handling::core::events::web_input_event_conversion::LocalFrameRootView,
        InteractionError,
    > {
        let (scale, origin) = self
            .RootView(|view| (view.InputEventsScaleFactor(), view.ViewportToRootFrame(Default::default())))
            .ok_or(InteractionError::DetachedFrame)?;
        Ok(
            interaction_event_handling::core::events::web_input_event_conversion::LocalFrameRootView {
                input_events_scale_factor: scale,
                visual_viewport_visible_rect_origin: origin,
                elastic_overscroll: Default::default(),
            },
        )
    }
    pub(crate) fn TransformMouseEvent(
        &self,
        event: &WebMouseEvent,
    ) -> Result<WebMouseEvent, InteractionError> {
        use interaction_event_handling::core::events::web_input_event_conversion as conversion;
        Ok(conversion::TransformWebMouseEvent(
            Some(&self.RootConversionView()?),
            event,
        ))
    }
    pub(crate) fn TransformPointerEvent(
        &self,
        event: &WebPointerEvent,
    ) -> Result<WebPointerEvent, InteractionError> {
        use interaction_event_handling::core::events::web_input_event_conversion as conversion;
        Ok(conversion::TransformWebPointerEvent(
            Some(&self.RootConversionView()?),
            event,
        ))
    }
    pub(crate) fn TransformWheelEvent(
        &self,
        event: &WebMouseWheelEvent,
    ) -> Result<WebMouseWheelEvent, InteractionError> {
        use interaction_event_handling::core::events::web_input_event_conversion as conversion;
        Ok(conversion::TransformWebMouseWheelEvent(
            Some(&self.RootConversionView()?),
            event,
        ))
    }
    pub(crate) fn TransformGestureEvent(
        &self,
        event: &crate::input_event::WebGestureEvent,
    ) -> Result<crate::input_event::WebGestureEvent, InteractionError> {
        let view = self.RootConversionView()?;
        let mut event = event.clone();
        event.SetFrameScale(view.input_events_scale_factor);
        event.SetFrameTranslate(
            view.visual_viewport_visible_rect_origin.OffsetFromOrigin() + view.elastic_overscroll,
        );
        Ok(event)
    }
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

/// Settings::GetShowContextMenuOnMouseUp of the input frame's Page
/// (web_frame_widget_impl.cc:1201,1264).
fn ShowContextMenuOnMouseUp<'scope>(
    owners: &InteractionAssembly<'scope>,
    turn: &dyn EventHandlerTurn<'scope>,
) -> bool {
    let dispatcher = owners.handler.Dispatcher(turn);
    let show_on_mouse_up = dispatcher
        .GetPage()
        .GetSettings()
        .is_some_and(|settings| settings.show_context_menu_on_mouse_up);
    show_on_mouse_up
}

/// The mouse-down buttons that raise the context menu
/// (web_frame_widget_impl.cc:1202-1210).
fn IsContextMenuMouseDown(event: &WebMouseEvent, control_click: bool) -> bool {
    let button = event.pointer_properties.button;
    if control_click {
        button == MouseButton::kRight
            || (button == MouseButton::kLeft
                && event.GetModifiers() & WebInputEvent::kControlKey != 0)
    } else {
        button == MouseButton::kRight
    }
}

/// WebFrameWidgetImpl::MouseContextMenu (web_frame_widget_impl.cc:1221-1253)
/// over the already transformed `event`. Rechrom has no
/// ContextMenuController to clear (cc:1222); the menu itself is the
/// embedder's.
fn MouseContextMenu<'scope>(
    owners: &InteractionAssembly<'scope>,
    turn: &dyn EventHandlerTurn<'scope>,
    event: &WebMouseEvent,
) {
    let mut transformed_event = event.clone();
    transformed_event.menu_source_type =
        interaction_input::ui::base::mojom::menu_source_type::MenuSourceType::kMouse;
    transformed_event.pointer_properties.id =
        interaction_event_dispatch::core::events::pointer_event_factory::PointerEventFactory::kMouseId;
    // cc:1229-1249: the hit node's frame's EventHandler sends it.
    owners
        .handler
        .SendContextMenuEventToTargetFrame(turn, &transformed_event);
}

/// All fields are existing live owners of the input's frame, bound for one
/// input by `event_handler_binding`.
pub(crate) struct InteractionAssembly<'scope> {
    pub handler: Rc<EventHandler>,
    /// The input's turn, which lends the frame's managers to the handler.
    pub turn: std::rc::Weak<dyn EventHandlerTurn<'scope> + 'scope>,
    /// The local root's EventHandler source: the widget's input clock, its
    /// input notifications and the Page's ChromeClient
    /// (WebFrameWidgetImpl is the local root's).
    pub widget_source: Rc<crate::event_handling_unit::event_handler_binding::PageEventHandlerSource>,
    /// The frame's place in its Page's frame tree (the accessibility hover's
    /// hit frame).
    pub domain: crate::event_handling_unit::event_handler_frame::PageEventHandlerFrameDomain,
    /// The local root's view for the root-view checks and the input
    /// transforms.
    pub widget: Rc<WidgetInputView>,
    /// The frame's EventDispatcher lent to this input: focus and IME
    /// (InputMethodController / Editor) host inputs dispatch through it.
    pub dispatcher: crate::event_dispatch_unit::dispatcher::EventDispatcher<'scope, 'scope>,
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
        let mut converted = if let Some(packet) = packet {
            ConvertedPacket(input, packet)?
        } else {
            input.ToWebEvent(owners.widget_source.InputTimestamp(input)?)?
        };
        // Stamp both queued packets and direct dispatch before cloning the
        // CurrentInputEvent. Reentrant listeners see the same widget facts
        // as the default handler, even when focus moves to another frame.
        let page = owners.widget_source.interaction.units.event_handling.Page();
        match &mut converted {
            ConvertedWebInputEvent::Keyboard(event) => {
                event.preferences = page.preferences.keyboard;
            }
            ConvertedWebInputEvent::Wheel(event) => {
                event.event_action = WebMouseWheelEvent::GetPlatformSpecificDefaultEventAction(
                    event, page.preferences.scroll.handle_wheel_modifiers,
                );
            }
            _ => {}
        }
        let timestamp = ConvertedTimestamp(&converted);
        let _current_input = EnterCurrentInputEvent(&converted);
        let result = match converted {
            ConvertedWebInputEvent::Gesture(event) => {
                owners.widget_source.NotifyInput(&event);
                let event = owners.widget.TransformGestureEvent(&event)?;
                if event.IsScrollEvent() {
                    return Err(InteractionError::SourceInput(
                        "gesture scroll requires compositor routing".into(),
                    ));
                }
                // WebFrameWidgetImpl::HandleGestureEvent: one adjusted hit for
                // both the page highlight and the normal event dispatch.
                use crate::interaction_contract::{InteractionEffect as Effect, InteractionOutput};
                use interaction_event_handling::core::input::event_handler_cursor_owners::BestTapNode;
                let targeted = owners.handler.TargetGestureEvent(&*turn, &event, false);
                let effect = match event.GetType() {
                    Type::kGestureShowPress => Some(Effect::SetTapHighlight(BestTapNode(&targeted.result))),
                    Type::kGestureTap | Type::kGestureTapCancel
                    | Type::kGestureShortPress | Type::kGestureLongPress => Some(Effect::FadeTapHighlight),
                    _ => None,
                };
                if let Some(effect) = effect {
                    (owners.widget_source.interaction.units.emit)(InteractionOutput::Effect(effect));
                }
                owners.handler.HandleTargetedGestureEvent(&*turn, &targeted)
            }
            ConvertedWebInputEvent::Mouse(event) => {
                owners.widget_source.NotifyInput(&event);
                // WidgetEventHandler's touch-accessibility hover reaches the
                // hit frame Document's ExistingAXObjectCache only when one
                // exists (web_frame_widget_impl.cc HandleInputEvent).
                if event.GetModifiers() & WebInputEvent::kIsTouchAccessibility != 0
                    && owners.widget_source.chrome.HasExistingAXObjectCache()
                {
                    // The hover hit-tests the local root at the event's
                    // root-frame position.
                    let transformed = owners.widget.TransformMouseEvent(&event)?;
                    if let Some((frame, point)) =
                        owners.domain.TouchAccessibilityHoverTarget(&transformed)?
                    {
                        // AXObjectCache::OnTouchAccessibilityHover.
                        let output = owners.widget_source.interaction.units.output.borrow().clone();
                        if let Some(output) = output {
                            output.Emit(interaction_output::ChromeEffect::TouchAccessibilityHover {
                                frame,
                                point: (point.x(), point.y()),
                            });
                        }
                    }
                }
                // widget_event_handler.cc:57-143 has no mouse-enter branch.
                if event.GetType() == Type::kMouseEnter {
                    return Ok(InteractionInputResult::WebInput(
                        WebInputEventResult::kNotHandled,
                    ));
                }
                if !owners.widget.HasRootView() {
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
                let event = owners.widget.TransformMouseEvent(&event)?;
                match event.GetType() {
                    Type::kContextMenu => owners.handler.SendContextMenuEvent(&*turn, &event, None),
                    Type::kMouseDown => {
                        owners.handler.HandleMousePressEvent(&*turn, &event);
                        // WebFrameWidgetImpl::HandleMouseDown
                        // (web_frame_widget_impl.cc:1189-1211): unless the
                        // menu shows on mouse up, dispatch the contextmenu
                        // event regardless of if the click was swallowed.
                        if owners.widget.HasRootView()
                            && !ShowContextMenuOnMouseUp(owners, &*turn)
                            && IsContextMenuMouseDown(&event, page.preferences.control_click_context_menu)
                        {
                            MouseContextMenu(owners, &*turn, &event);
                        }
                        WebInputEventResult::kHandledSystem
                    }
                    Type::kMouseUp => {
                        let result = owners.handler.HandleMouseReleaseEvent(&*turn, &event);
                        // WebFrameWidgetImpl::HandleMouseUp
                        // (web_frame_widget_impl.cc:1255-1271): on Windows
                        // the contextmenu event follows the right-button up.
                        if owners.widget.HasRootView()
                            && ShowContextMenuOnMouseUp(owners, &*turn)
                            && event.pointer_properties.button == MouseButton::kRight
                        {
                            MouseContextMenu(owners, &*turn, &event);
                        }
                        result
                    }
                    Type::kMouseMove => {
                        let coalesced = MouseSamples(packet, true, &owners.widget)?;
                        let predicted = MouseSamples(packet, false, &owners.widget)?;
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
                owners.widget_source.NotifyInput(&event);
                if !owners.widget.HasRootView() {
                    return Ok(InteractionInputResult::WebInput(
                        WebInputEventResult::kNotHandled,
                    ));
                }
                let event = owners.widget.TransformPointerEvent(&event)?;
                let InputEvent::Pointer(host) = input else {
                    unreachable!()
                };
                let convert = |sample: &crate::input_event::PointerEvent| {
                    owners
                        .widget
                        .TransformPointerEvent(&sample.ToWebEvent(timestamp)?)
                };
                let coalesced = if packet.is_some() {
                    PointerSamples(packet, true, &owners.widget)?
                } else {
                    host.coalesced
                        .iter()
                        .map(convert)
                        .collect::<Result<Vec<_>, _>>()?
                };
                let predicted = if packet.is_some() {
                    PointerSamples(packet, false, &owners.widget)?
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
                    owners.widget_source.NotifyInput(&pointer);
                    if !owners.widget.HasRootView() {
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
                            owners.widget.TransformPointerEvent(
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
                        owners.widget_source.NotifyInput(&pointer);
                        if !owners.widget.HasRootView() {
                            return Ok(InteractionInputResult::WebInput(
                                WebInputEventResult::kNotHandled,
                            ));
                        }
                        let pointer = owners.widget.TransformPointerEvent(&pointer)?;
                        owners
                            .handler
                            .HandlePointerEvent(&*turn, &pointer, &coalesced, &predicted);
                    }
                    owners.handler.DispatchBufferedTouchEvents(&*turn, )
                }
            }
            ConvertedWebInputEvent::Keyboard(event) => {
                owners.widget_source.NotifyInput(&event);
                owners.keyboard.HandleKeyboardEvent(&event)?
            }
            ConvertedWebInputEvent::Wheel(event) => {
                let wheel = &owners.wheel;
                owners.widget_source.NotifyInput(&event);
                if !owners.widget.HasRootView() {
                    return Ok(InteractionInputResult::WebInput(
                        WebInputEventResult::kNotHandled,
                    ));
                }
                let event = owners.widget.TransformWheelEvent(&event)?;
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
    host: &WidgetInputView,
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
    host: &WidgetInputView,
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
