//! Widget input dispatch over the page's live handler and listener turn.
//! The widget exists for the root packet only. Each contacted frame lends
//! its own EventHandler to the same turn.

use crate::event_handling_unit::event_handler_binding::BoundWidget;
use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_input::public::common::input::web_input_event::{WebInputEvent, WebInputEventPayload};
use interaction_input::public::common::input::web_keyboard_event::WebKeyboardEvent;
use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;
use interaction_input::public::common::input::web_touch_event::WebTouchEvent;
use interaction_input::public::common::input::web_pointer_event::WebPointerEvent;

use crate::frame_aligned_input_queue::BorrowedInputPacket;
use crate::input_event::{ConvertedWebInputEvent, InputEvent, WebGestureEvent, WebInputConversionError};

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
pub(crate) fn EnterCurrentInputEvent(event: ConvertedWebInputEvent) -> CurrentInputScope {
    CurrentInputScope(CURRENT_INPUT.with(|current| current.replace(Some(event))))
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
    /// WebFrameWidgetImpl::LocalRoot is attached.
    pub(crate) fn HasLocalRoot(&self) -> bool {
        self.RootView(|view| view.IsAttached()).unwrap_or(false)
    }
    /// LocalFrameView's input conversion facts of the local root: its
    /// InputEventsScaleFactor; it has no active VisualViewport offset or
    /// elastic overscroll.
    pub(crate) fn RootConversionView(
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
}

/// Immediate keys have neither coalesced samples nor a queue latency owner.
/// The registry and the handler borrow the same event through listener reentry.
#[derive(Clone, Copy)]
pub(crate) enum WidgetEvent<'a> {
    Key(&'a WebKeyboardEvent),
    Packet(BorrowedInputPacket<'a>),
}

impl<'a> WidgetEvent<'a> {
    pub(crate) fn Payload(self) -> &'a dyn WebInputEventPayload {
        match self {
            Self::Key(key) => key,
            Self::Packet(packet) => packet.Event(),
        }
    }
}

impl BoundWidget<'_, '_> {
    /// Dispatches the queue's canonical packet. In particular, do not round-trip
    /// queued timestamps, dispatch type, transformed coordinates or predicted
    /// samples through the host-facing InputEvent projection.
    pub(crate) fn DispatchPacket(
        &self,
        engine: &interaction_event_handling::EventHandlingEngine,
        input: &InputEvent,
        event: WidgetEvent<'_>,
    ) -> Result<WebInputEventResult, InteractionError> {
        let owners = self;
        let turn = self.turn;
        let target = match input {
            InputEvent::Mouse(event) => event.target_node_id,
            InputEvent::Pointer(event) => event.target_node_id,
            InputEvent::Touch(_) | InputEvent::Gesture(_) => None,
            InputEvent::Wheel(_) => unreachable!("wheel packets enter DispatchWheel"),
            InputEvent::Key(event) => event.target_node_id,
            _ => unreachable!("host-only inputs have no widget packet"),
        };
        if let Some(target) = target {
            return Err(InteractionError::TargetedRawInput(target));
        }
        let packet = match event {
            WidgetEvent::Key(key) => return Ok(self.DispatchKey(engine, key.clone())),
            WidgetEvent::Packet(packet) => packet,
        };
        let result = match input {
            InputEvent::Key(_) => self.DispatchKey(engine, PacketEvent::<WebKeyboardEvent>(packet)?.clone()),
            InputEvent::Pointer(_) | InputEvent::Touch(_) => {
                // Nested script sees the original widget event. The pointer
                // engine borrows the packet including all coalesced samples.
                let current = if matches!(input, InputEvent::Pointer(_)) {
                    ConvertedWebInputEvent::Pointer(PacketEvent::<WebPointerEvent>(packet)?.clone())
                } else {
                    ConvertedWebInputEvent::Touch(PacketEvent::<WebTouchEvent>(packet)?.clone())
                };
                let _current = EnterCurrentInputEvent(current);
                engine.HandlePointerInput(
                    packet,
                    self.handler,
                    turn,
                    &|event| self.widget_source.NotifyInput(event),
                    &|| self.widget.RootConversionView().ok(),
                ).map_err(InteractionError::InvalidPacket)?
            }
            InputEvent::Gesture(_) => {
                let event = PacketEvent::<WebGestureEvent>(packet)?.clone();
                let _current = EnterCurrentInputEvent(ConvertedWebInputEvent::Gesture(event.clone()));
                owners.widget_source.NotifyInput(&event);
                let view = owners.widget.RootConversionView()?;
                if event.IsScrollEvent() {
                    return Err(InteractionError::SourceInput(
                        "gesture scroll requires compositor routing".into(),
                    ));
                }
                use crate::interaction_contract::{InteractionEffect as Effect, InteractionOutput};
                let emit = &owners.widget_source.interaction.units.emit;
                engine.HandleGestureInput(
                    event,
                    &view,
                    owners.handler,
                    turn,
                    &|node| emit(InteractionOutput::Effect(Effect::SetTapHighlight(node))),
                    &|| emit(InteractionOutput::Effect(Effect::FadeTapHighlight)),
                )
            }
            InputEvent::Mouse(_) => {
                let event = PacketEvent::<WebMouseEvent>(packet)?.clone();
                let _current = EnterCurrentInputEvent(ConvertedWebInputEvent::Mouse(event.clone()));
                let page = owners.widget_source.Input().Page();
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
                engine.HandleMouseInput(
                    event,
                    packet,
                    owners.handler,
                    turn,
                    &|| owners.widget.RootConversionView().ok(),
                    page.preferences.control_click_context_menu,
                ).map_err(InteractionError::InvalidPacket)?
            }
            _ => return Err(InteractionError::InvalidPacket("expected a widget input")),
        };
        Ok(result)
    }

    fn DispatchKey(
        &self,
        engine: &interaction_event_handling::EventHandlingEngine,
        mut key: WebKeyboardEvent,
    ) -> WebInputEventResult {
        let widget = self.widget_source.Input();
        let page = widget.Page();
        key.preferences = page.preferences.keyboard;
        let _current = EnterCurrentInputEvent(ConvertedWebInputEvent::Keyboard(key.clone()));
        self.widget_source.NotifyInput(&key);
        engine.HandleKeyboardInput(&key, &widget.widget_keyboard, &page.preferences, self)
    }
}

/// Validate the host projection against the canonical packet without
/// projecting or cloning payloads for unrelated input engines.
pub(crate) fn PacketEvent<T: WebInputEventPayload + 'static>(
    packet: BorrowedInputPacket<'_>,
) -> Result<&T, InteractionError> {
    packet.Event().AsAny().downcast_ref::<T>().ok_or(
        InteractionError::InvalidPacket("host input and canonical payload disagree"),
    )
}
