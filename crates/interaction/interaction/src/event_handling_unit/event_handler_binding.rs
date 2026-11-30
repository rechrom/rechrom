//! Typed construction of a synchronous EventHandler binding. The embedding
//! supplies frame/client leaves; the retained managers and their ordering stay
//! inside Interaction. No borrowed dispatch scope is retained by the host.
use std::{cell::RefCell, rc::Rc};

mod manager_dispatch;

use crate::event_handling_unit::event_handler_services::EventHandlerTaskRunner;
use crate::event_handling_unit::event_handler_frame::{
    PageEventHandlerCoordinates, PageEventHandlerFrameDomain, PageEventHandlerFrameInputClient,
    PageEventHandlerHitTestLifecycle,
};
use crate::native_interaction::InteractionHost;

/// Durable scalar and geometry connections to the embedding's live frame.
/// The per-call Domain view resolves only bindings in this input transaction;
/// it must not keep a scoped EventHandler after the transaction returns.
pub trait PageEventHandlerEmbedding {
    fn HitTestLifecycle(&self) -> Rc<dyn PageEventHandlerHitTestLifecycle>;
    fn Coordinates(&self) -> Rc<dyn PageEventHandlerCoordinates>;
    fn FrameDomain(&self) -> Rc<dyn PageEventHandlerFrameDomain>;
    fn FrameInputClient(&self) -> Rc<dyn PageEventHandlerFrameInputClient>;
    fn ChromeClient(&self) -> Rc<dyn crate::event_handling_unit::event_handler_frame::PageEventHandlerChromeClient>;
    fn CursorClient(&self) -> Rc<dyn crate::event_handling_unit::event_handler_frame::PageEventHandlerCursorClient>;
    fn MiddleClickAutoscrollFrame(
        &self,
    ) -> Option<Rc<dyn interaction_default::core::page::autoscroll_controller::AutoscrollFrame>>;
    fn Host(&self) -> Rc<dyn InteractionHost>;
    fn Timers(&self) -> Rc<dyn EventHandlerTaskRunner>;
    fn InputWidgetScale(&self) -> f32;
    fn PageActive(&self) -> bool;
    fn CursorVisible(&self) -> Option<bool>;
    fn NativeFrameSource(&self, identity: &Rc<()>) -> Option<Rc<PageEventHandlerSource>>;
}

/// An opaque retained source handle. It carries only the already existing
/// Interaction/Document owners and frame leaves; a binding lends the current
/// listener scope rather than retaining a runtime or a Layout loan here.
pub struct PageEventHandlerSource {
    pub(crate) interaction: crate::frame::Interaction<'static>,
    pub(crate) document: crate::InteractionDocument,
    pub(crate) embedding: Rc<dyn PageEventHandlerEmbedding>,
}

use crate::frame_aligned_input_queue::BorrowedInputPacket;
use crate::input_event::{
    CompositionEvent, ConvertedWebInputEvent, FocusEvent, InputEvent, TextInputEvent, WheelEvent,
};
use crate::native_interaction::{
    Interaction as NativeInteraction, InteractionAssembly, InteractionError,
    InteractionFocusInput, InteractionInputCompletion, InteractionInputMethod,
    InteractionInputResult, InteractionWheelInput, InteractionWidgetKeyboardInput,
};
use crate::{
    event_dispatch_unit::event::EventListenerDispatcher,
    frame::InteractionFragmentSource,
    interaction_contract::{InteractionOutputEmitter, InteractionResult},
    event_dispatch_unit::dispatcher::{DispatchEventResult, EventDispatcher},
};
use crate::event_handling_unit::event_handler_frame::{
    PageEventHandlerFrame, PageEventHandlerFrameOwners, PageEventHandlerFrameRegistry,
    RequiredEventHandlerPort,
};
use crate::core::frame::web_frame_widget_impl::{
    FocusedPluginKeyboardState, WidgetKeyboardContext, WidgetKeyboardState,
};
use crate::core::input::event_handler::{
    EventHandler, EventHandlerFrame, EventHandlerMembers,
    EventHandlerTimerTask, EventHandlerTurn,
};
use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_input::public::common::input::web_mouse_wheel_event::WebMouseWheelEvent;
use interaction_input::public::common::input::{
    web_input_event::Type, web_keyboard_event::WebKeyboardEvent,
};
use std::{cell::Cell, collections::HashMap, rc::Weak};

struct NativeFocusBinding<'listener, 'frame>(EventDispatcher<'listener, 'frame>);
impl InteractionFocusInput for NativeFocusBinding<'_, '_> {
    fn HandleFocus(
        &self,
        event: &FocusEvent,
        _output: &InteractionOutputEmitter,
    ) -> Result<InteractionResult, InteractionError> {
        let result = self.0.DispatchHostFocus(event);
        Ok(InteractionResult {
            target_node_id: result.target_node_id,
            default_prevented: result.default_prevented,
            propagation_stopped: result.propagation_stopped,
            input_result: None,
        })
    }

    fn HandleFocusWithLocalEvents(
        &self,
        event: &FocusEvent,
        output: &InteractionOutputEmitter,
        _local_events: &dyn interaction_event_dispatch::core::dom::events::event_path::LocalEventDispatch,
    ) -> Result<InteractionResult, InteractionError> {
        self.HandleFocus(event, output)
    }
}

struct NativeInputMethodBinding<'listener, 'frame>(EventDispatcher<'listener, 'frame>);
impl InteractionInputMethod for NativeInputMethodBinding<'_, '_> {
    fn HandleComposition(
        &self,
        event: &CompositionEvent,
        _output: &InteractionOutputEmitter,
    ) -> Result<InteractionInputResult, InteractionError> {
        let result = self.0.DispatchHostComposition(event);
        Ok(InteractionInputResult::DOM(InteractionResult {
            target_node_id: result.target_node_id,
            default_prevented: result.default_prevented,
            propagation_stopped: result.propagation_stopped,
            input_result: None,
        }))
    }

    fn HandleTextInput(
        &self,
        event: &TextInputEvent,
        _output: &InteractionOutputEmitter,
    ) -> Result<InteractionInputResult, InteractionError> {
        let result = self.0.DispatchHostTextInput(event);
        Ok(InteractionInputResult::DOM(InteractionResult {
            target_node_id: result.target_node_id,
            default_prevented: result.default_prevented,
            propagation_stopped: result.propagation_stopped,
            input_result: None,
        }))
    }
}

struct WidgetKeyboardBinding<'scope> {
    registry: Weak<BindingRegistry<'scope>>,
    domain: Rc<dyn PageEventHandlerFrameDomain>,
    host: Rc<dyn InteractionHost>,
    state: Rc<WidgetKeyboardState>,
}
impl InteractionWidgetKeyboardInput for WidgetKeyboardBinding<'_> {
    fn HandleKeyboardEvent(
        &self,
        event: &WebKeyboardEvent,
    ) -> Result<WebInputEventResult, InteractionError> {
        if event.GetType() == Type::kChar {
            self.state.HandleCharEvent(self, event)
        } else {
            self.state.HandleKeyEvent(self, event)
        }
    }
}
impl<'scope> WidgetKeyboardContext for WidgetKeyboardBinding<'scope> {
    type Frame = Rc<BoundFrame<'scope>>;
    type Error = InteractionError;
    fn HandlePopupKeyEvent(
        &self,
        event: &WebKeyboardEvent,
    ) -> Result<Option<WebInputEventResult>, Self::Error> {
        self.host.HandlePopupKeyEvent(event)
    }
    fn PagePopupCopyPasteEnabled(&self) -> bool {
        self.host.PagePopupCopyPasteEnabled()
    }
    fn FocusedCoreFrame(&self) -> Result<Option<Self::Frame>, Self::Error> {
        self.domain
            .FocusedCoreFrameIdentity()
            .map(|identity| {
                self.registry
                    .upgrade()
                    .ok_or(InteractionError::DetachedFrame)?
                    .Bind(&identity)
            })
            .transpose()
    }
    fn HasLocalRoot(&self) -> bool {
        self.host.HasLocalRoot()
    }
    fn KeyEvent(&self, frame: &Self::Frame, event: &WebKeyboardEvent) -> WebInputEventResult {
        let turn = self.registry.upgrade().expect("live input turn");
        frame.handler.KeyEvent(&*turn, event)
    }
    fn HandleAccessKey(&self, frame: &Self::Frame, event: &WebKeyboardEvent) -> bool {
        let turn = self.registry.upgrade().expect("live input turn");
        frame.handler.HandleAccessKey(&*turn, event)
    }
    fn FocusedPluginKeyboardState(&self) -> Result<FocusedPluginKeyboardState, Self::Error> {
        self.host.FocusedPluginKeyboardState()
    }
    fn SendKeyboardContextMenu(&self) -> Result<(), Self::Error> {
        let Some(frame) = self.FocusedCoreFrame()? else {
            return Ok(());
        };
        // frame->GetEventHandler().ShowNonLocatedContextMenu(nullptr,
        // kKeyboard) (event_handler.cc:2226-2382); its leaf failures fail
        // the input at its end.
        let turn = self.registry.upgrade().ok_or(InteractionError::DetachedFrame)?;
        frame.handler.ShowNonLocatedContextMenu(
            &*turn,
            None,
            interaction_input::ui::base::mojom::menu_source_type::MenuSourceType::kKeyboard,
        );
        Ok(())
    }
}

impl From<RequiredEventHandlerPort> for InteractionError {
    fn from(port: RequiredEventHandlerPort) -> Self {
        Self::SourceInput(format!("EventHandler required port: {port:?}"))
    }
}

struct WheelInput<'scope> {
    dispatcher: EventDispatcher<'scope, 'scope>,
    routing: Rc<interaction_scrolling::core::input::event_handler::EventHandlerScrollRouting>,
    fragments: Option<InteractionFragmentSource<'scope>>,
}
impl InteractionWheelInput for WheelInput<'_> {
    fn HandleWheelEvent(
        &self,
        event: &WebMouseWheelEvent,
        _: &WheelEvent,
        _: &InteractionOutputEmitter,
    ) -> Result<WebInputEventResult, InteractionError> {
        let (_, input) = self
            .dispatcher
            .DispatchNativeWheelEventWithResult(
                self.routing.GetMouseWheelEventManager(),
                event,
                self.fragments.ok_or_else(|| {
                    InteractionError::SourceInput(
                        "wheel requires the current resident fragment loan".into(),
                    )
                })?,
            )
            .map_err(|error| InteractionError::SourceInput(format!("{error:?}")))?;
        Ok(input)
    }
}

/// Drains the frame's EventHandler members' failures of this input.
struct Completion {
    operations: Rc<crate::event_handling_unit::event_handler_operations::PageEventHandlerOperations>,
}
impl InteractionInputCompletion for Completion {
    fn Finish(&self) -> Result<(), InteractionError> {
        crate::event_handling_unit::event_handler_operations::EventHandlerManagersFinish(
            &self.operations,
        )
    }
}

struct BoundFrame<'scope> {
    /// The frame's LocalFrame (constructed once per frame Document).
    frame: Rc<PageEventHandlerFrame>,
    handler: Rc<EventHandler>,
    input: NativeInteraction<'scope, crate::editing_unit::editing_owners::PageEditingOwners>,
    completion: Rc<Completion>,
    /// The frame's dispatcher bound to this input.
    dispatcher: EventDispatcher<'scope, 'scope>,
    _state: crate::frame::EmitStateMutationAtExit,
    _handling: Option<crate::event_handling_unit::source_input_managers::HandlingInputEventScope>,
}

/// The only scoped frame cache. Entries retain existing state handles and the
/// current listener scope, never fragment snapshots or another interaction tree.
struct BindingRegistry<'scope> {
    script_invocation:
        Option<&'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation>,
    root: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    input: Option<&'scope InputEvent>,
    packet: Option<BorrowedInputPacket<'scope>>,
    fragments: Option<InteractionFragmentSource<'scope>>,
    result: Rc<Cell<DispatchEventResult>>,
    /// The input's converted keyboard event, when the input is a key.
    key: Option<WebKeyboardEvent>,
    bindings: RefCell<HashMap<usize, Rc<BoundFrame<'scope>>>>,
    error: RefCell<Option<InteractionError>>,
    self_: Weak<Self>,
}
// The turn lends each bound frame's LocalFrame and dispatcher. A frame is
// bound before any of its EventHandler's entry points can run (the input's
// own frame first, other frames through TryFrame).
impl<'scope> EventHandlerTurn<'scope> for BindingRegistry<'scope> {
    fn Frame(&self, frame: &Rc<()>) -> Rc<dyn EventHandlerFrame<'scope> + 'scope> {
        self.Bound(frame).frame.clone()
    }
    fn TryFrame(&self, frame: &Rc<()>) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        match self.Bind(frame) {
            Ok(binding) => Some(binding.frame.clone()),
            Err(error) => {
                let mut slot = self.error.borrow_mut();
                if slot.is_none() {
                    *slot = Some(error);
                }
                None
            }
        }
    }
    fn Dispatcher(
        &self,
        frame: &Rc<()>,
    ) -> Rc<dyn crate::core::input::event_handler::LocalFrameEventDispatch<'scope> + 'scope> {
        let bound = self.Bound(frame);
        Rc::new(manager_dispatch::BoundFrameDispatch {
            dispatcher: bound.dispatcher.clone(),
            registry: self.self_.upgrade().expect("live input registry"),
            operations: bound.completion.operations.clone(),
        })
    }
}
impl<'scope> BindingRegistry<'scope> {
    fn Bound(&self, identity: &Rc<()>) -> Rc<BoundFrame<'scope>> {
        self.Bind(identity)
            .unwrap_or_else(|error| std::panic::panic_any(error))
    }
    fn Bind(&self, identity: &Rc<()>) -> Result<Rc<BoundFrame<'scope>>, InteractionError> {
        let key = Rc::as_ptr(identity) as usize;
        if let Some(binding) = self.bindings.borrow().get(&key).cloned() {
            return Ok(binding);
        }
        let source = if Rc::ptr_eq(identity, &self.root.embedding.FrameDomain().Identity()) {
            self.root.clone()
        } else {
            self.root
                .embedding
                .NativeFrameSource(identity)
                .ok_or(InteractionError::DetachedFrame)?
        };
        let stage = source
            .interaction
            .WithOptionalScopedListeners(self.listeners.clone());
        // The frame's one dispatcher (EventDispatchUnit), lent this input's
        // turn: its listener scope, script invocation and result slot.
        let dispatcher = stage.DispatcherForInput(
            &source.document,
            self.script_invocation,
            self.result.clone(),
        );
        let owners = &stage.units.event_handling.source_input;
        let handling = self
            .input
            .is_some()
            .then(|| owners.pointer_frame.EnterHandlingInputEvent());
        let pointer_binding = stage.units.event_handling.pointer_binding.borrow().clone().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler resident geometry is not bound".into())
        })?;
        let scroll = stage.units.scrolling.native_scroll.borrow().clone().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler ScrollManager is not bound".into())
        })?;
        let routing = stage.units.scrolling.native_wheel.borrow().clone().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler MouseWheelEventManager is not bound".into())
        })?;
        // The frame's EventHandler identity and timers were constructed once
        // with its EventHandlingUnit entry; this binding only lends them.
        let timers = stage.units.event_handling.Timers().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler timers are not bound".into())
        })?;
        if stage.units.event_handling.mouse_frame_geometry.borrow().is_none() {
            return Err(InteractionError::SourceInput(
                "EventHandler mouse frame geometry is not bound".into(),
            ));
        }
        // EventHandler's managers, constructed once with the frame's
        // EventHandlingUnit entry; each call takes this turn.
        let managers = stage.units.event_handling.Managers(identity);
        let local_root_identity = source.embedding.FrameDomain().LocalFrameRootIdentity();
        let local_root_source = if Rc::ptr_eq(identity, &local_root_identity) {
            source.clone()
        } else {
            source
                .embedding
                .NativeFrameSource(&local_root_identity)
                .ok_or(InteractionError::DetachedFrame)?
        };
        // Source: event_handler.cc:269-302, in member order. A child frame
        // shares its local root's EventHandlerRegistry (the constructor's
        // IsLocalRoot() branch).
        // The frame's own EventHandler, constructed once over these owners;
        // its managers are the frame's own.
        let handler = stage.units.event_handling.EventHandler(EventHandlerMembers {
            frame_identity: identity.clone(),
            timers,
            event_handler_registry: local_root_source
                .interaction
                .NativeDispatchState(&local_root_source.document),
            scroll_manager: scroll.ScrollManager(),
            scroll_routing: routing.clone(),
            managers,
        });
        // The frame's LocalFrame, constructed once over these owners. Blink's
        // AutoscrollController (middle click included) belongs to Page, for
        // events entering a child Frame too.
        let frame = stage.units.event_handling.LocalFrame(PageEventHandlerFrameOwners {
            embedding: source.embedding.clone(),
            document: source.document.clone(),
            targets: dispatcher.KeyboardTargets(),
            geometry: pointer_binding.geometry.clone(),
            controls: pointer_binding.controls.clone(),
            handler: handler.clone(),
            autoscroll: stage.units.event_handling.AutoscrollController(),
            mouse: owners.mouse.clone(),
        })?;
        // Node::DefaultEventHandler reaches this frame's EventHandler with
        // this input's turn (node.cc:3406-3437).
        let event_handler_turn: Weak<dyn EventHandlerTurn<'scope> + 'scope> = self.self_.clone();
        dispatcher.SetEventHandlerTurn(event_handler_turn);
        let wheel = Rc::new(WheelInput {
            dispatcher: dispatcher.clone(),
            routing,
            fragments: self.fragments,
        });
        let completion = Rc::new(Completion {
            operations: stage.units.event_handling.Operations(identity),
        });
        let input = NativeInteraction::new(InteractionAssembly {
            handler: handler.clone(),
            turn: self.self_.clone(),
            host: source.embedding.Host(),
            editor: stage.units.editing.editor.clone(),
            dom_events: Rc::new(dispatcher.clone()),
            output: stage.units.emit.clone(),
            completion: completion.clone(),
            keyboard: Rc::new(WidgetKeyboardBinding {
                registry: self.self_.clone(),
                domain: source.embedding.FrameDomain(),
                host: source.embedding.Host(),
                state: local_root_source
                    .interaction
                    .units
                    .event_handling
                    .widget_keyboard
                    .clone(),
            }),
            wheel: Some(wheel.clone()),
            input_method: Some(Rc::new(NativeInputMethodBinding(dispatcher.clone()))),
            focus: Some(Rc::new(NativeFocusBinding(dispatcher.clone()))),
            forms: None,
        });
        let bound = Rc::new(BoundFrame {
            frame,
            handler,
            input,
            completion,
            dispatcher: dispatcher.clone(),
            _state: stage.ExitGuard(),
            _handling: handling,
        });
        self.bindings.borrow_mut().insert(key, bound.clone());
        Ok(bound)
    }
    fn Finish(&self) -> Result<(), InteractionError> {
        let mut first = self.error.borrow_mut().take();
        for binding in self.bindings.borrow().values() {
            if let Err(error) = binding.completion.Finish() {
                if first.is_none() {
                    first = Some(error);
                }
            }
        }
        first.map_or(Ok(()), Err)
    }
}

// Managers resolve source frames synchronously through the registry. Clear its
// scoped cache on all exits (including unwind) to break the cache/manager edge;
// no listener runtime scope may be kept alive by an Rc cycle.
struct RegistryCleanup<'scope>(Rc<BindingRegistry<'scope>>);
impl Drop for RegistryCleanup<'_> {
    fn drop(&mut self) {
        self.0.bindings.borrow_mut().clear();
    }
}
impl<'scope> PageEventHandlerFrameRegistry<'scope> for BindingRegistry<'scope> {
    fn Turn(&self) -> &dyn EventHandlerTurn<'scope> {
        self
    }
    fn InputDispatcher(&self, identity: &Rc<()>) -> EventDispatcher<'scope, 'scope> {
        self.Bound(identity).dispatcher.clone()
    }
    fn Modifiers(&self) -> i32 {
        self.packet
            .map_or(0, |packet| packet.Event().Event().GetModifiers())
    }
    fn CurrentKey(&self) -> Option<(&crate::input_event::KeyEvent, &WebKeyboardEvent)> {
        match (self.input, self.key.as_ref()) {
            (Some(InputEvent::Key(host)), Some(web)) => Some((host, web)),
            _ => None,
        }
    }
    fn PageActive(&self, identity: &Rc<()>) -> bool {
        self.FrameSource(identity).embedding.PageActive()
    }
    fn CursorVisible(&self, identity: &Rc<()>) -> Option<bool> {
        self.FrameSource(identity).embedding.CursorVisible()
    }
    fn FrameDomain(&self, identity: &Rc<()>) -> Rc<dyn PageEventHandlerFrameDomain> {
        self.FrameSource(identity).embedding.FrameDomain()
    }
}
impl BindingRegistry<'_> {
    /// The frame's retained source handle, the root's or a child frame's.
    fn Source(&self, identity: &Rc<()>) -> Option<Rc<PageEventHandlerSource>> {
        if Rc::ptr_eq(identity, &self.root.embedding.FrameDomain().Identity()) {
            Some(self.root.clone())
        } else {
            self.root.embedding.NativeFrameSource(identity)
        }
    }
    /// The source of a frame this input already bound.
    fn FrameSource(&self, identity: &Rc<()>) -> Rc<PageEventHandlerSource> {
        self.Source(identity)
            .unwrap_or_else(|| std::panic::panic_any(InteractionError::DetachedFrame))
    }
}

pub(crate) fn DispatchPageInput<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    input: &'scope InputEvent,
    fragments: InteractionFragmentSource<'scope>,
    packet: Option<BorrowedInputPacket<'scope>>,
    script_invocation: Option<
        &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    >,
) -> Result<InteractionResult, InteractionError> {
    let key = match (input, packet) {
        (InputEvent::Key(_), Some(packet)) => {
            match crate::native_interaction::ConvertedPacket(input, packet)? {
                ConvertedWebInputEvent::Keyboard(web) => Some(web),
                _ => None,
            }
        }
        _ => None,
    };
    let identity = source.embedding.FrameDomain().Identity();
    let registry = Rc::new_cyclic(|self_| BindingRegistry {
        script_invocation,
        root: source,
        listeners,
        input: Some(input),
        packet,
        fragments: Some(fragments),
        result: Rc::new(Cell::new(Default::default())),
        key,
        bindings: Default::default(),
        error: Default::default(),
        self_: self_.clone(),
    });
    let _cleanup = RegistryCleanup(registry.clone());
    let binding = registry.Bind(&identity)?;
    let input_result = match packet {
        Some(packet) => binding.input.DispatchPacket(input, packet),
        None => binding.input.Dispatch(input),
    };
    registry.Finish()?;
    let input_result = match input_result? {
        InteractionInputResult::WebInput(result) => Some(result),
        _ => None,
    };
    let result = registry.result.get();
    Ok(InteractionResult {
        target_node_id: result.target_node_id,
        default_prevented: result.default_prevented,
        propagation_stopped: result.propagation_stopped,
        input_result,
    })
}

/// Re-enter EventHandler's retained MouseEventManager for Blink's synthetic
/// hover update. The source manager owns the current pressed-button state and
/// constructs the WebMouseEvent; the embedding only supplies the current
/// resident fragment lease used by hit testing.
pub(crate) fn RecomputePageMouseHoverState<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    fragments: InteractionFragmentSource<'scope>,
    script_invocation: Option<
        &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    >,
) -> Result<(), InteractionError> {
    let identity = source.embedding.FrameDomain().Identity();
    let registry = Rc::new_cyclic(|self_| BindingRegistry {
        script_invocation,
        root: source,
        listeners,
        input: None,
        packet: None,
        fragments: Some(fragments),
        result: Rc::new(Cell::new(Default::default())),
        key: None,
        bindings: Default::default(),
        error: Default::default(),
        self_: self_.clone(),
    });
    let _cleanup = RegistryCleanup(registry.clone());
    let binding = registry.Bind(&identity)?;
    binding.handler.MarkHoverStateDirty(&*registry);
    binding.handler.RecomputeMouseHoverStateIfNeeded(&*registry);
    registry.Finish()
}

pub(crate) fn RunPageEventHandlerTimer<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    task: &EventHandlerTimerTask,
) -> Result<(), InteractionError> {
    let source = if Rc::ptr_eq(
        &task.frame_identity,
        &source.embedding.FrameDomain().Identity(),
    ) {
        source
    } else {
        let Some(current) = source.embedding.NativeFrameSource(&task.frame_identity) else {
            return Ok(());
        };
        current
    };
    if !source
        .interaction
        .units.event_handling.source_input
        .EventHandlerState()
        .IsCurrentTimerTask(task)
    {
        return Ok(());
    }
    let registry = Rc::new_cyclic(|self_| BindingRegistry {
        script_invocation: None,
        root: source,
        listeners,
        input: None,
        packet: None,
        fragments: None,
        result: Rc::new(Cell::new(Default::default())),
        key: None,
        bindings: Default::default(),
        error: Default::default(),
        self_: self_.clone(),
    });
    let _cleanup = RegistryCleanup(registry.clone());
    let binding = registry.Bind(&task.frame_identity)?;
    binding.handler.RunTimerTask(&*registry, task);
    registry.Finish()
}

/// One turn for a widget entry that is not an input packet (a drag target
/// action or the drag source's completion): the frame registry the entry's
/// EventHandler and DragController calls bind their frames through.
fn RunWidgetTurn<'scope, T>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    script_invocation: Option<
        &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    >,
    run: impl FnOnce(&dyn EventHandlerTurn<'scope>, &Rc<()>) -> T,
) -> Result<T, InteractionError> {
    let local_root = source.embedding.FrameDomain().LocalFrameRootIdentity();
    let registry = Rc::new_cyclic(|self_| BindingRegistry {
        script_invocation,
        root: source,
        listeners,
        input: None,
        packet: None,
        fragments: None,
        result: Rc::new(Cell::new(Default::default())),
        key: None,
        bindings: Default::default(),
        error: Default::default(),
        self_: self_.clone(),
    });
    let _cleanup = RegistryCleanup(registry.clone());
    registry.Bind(&local_root)?;
    let value = run(&*registry, &local_root);
    registry.Finish()?;
    Ok(value)
}

/// WebFrameWidgetImpl's drag target entries (web_frame_widget_impl.cc:
/// 650-750,1499-1525) through one turn over the local root.
pub(crate) fn RunPageDragTarget<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    script_invocation: Option<
        &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    >,
    event: &interaction_input::public::common::input::web_mouse_event::WebMouseEvent,
    action: &interaction_default::core::page::drag_controller::DragTargetAction,
) -> Result<interaction_default::core::page::drag_controller::DragTargetOperation, InteractionError>
{
    RunWidgetTurn(source, listeners, script_invocation, |turn, local_root| {
        crate::core::frame::web_frame_widget_impl::DragTarget(turn, local_root, action, event)
    })?
    .map_err(|leaf| InteractionError::SourceInput(format!("DragController {leaf}")))
}

/// WebFrameWidgetImpl::DragSourceEndedAt (web_frame_widget_impl.cc:752-791)
/// through one turn over the local root.
pub(crate) fn RunPageDragSourceEndedAt<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    script_invocation: Option<
        &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    >,
    event: &interaction_input::public::common::input::web_mouse_event::WebMouseEvent,
    operation: interaction_event_dispatch::core::clipboard::data_transfer::DragOperation,
) -> Result<(), InteractionError> {
    RunWidgetTurn(source, listeners, script_invocation, |turn, local_root| {
        crate::core::frame::web_frame_widget_impl::DragSourceEndedAt(
            turn, local_root, event, operation,
        )
    })
}

/// Page::Animate's AutoscrollController::Animate (page_animator.cc
/// ServiceScriptedAnimations, autoscroll_controller.cc Animate) in this
/// frame, the frame of the autoscrolling LayoutObject, through one turn:
/// the selection autoscroll's UpdateSelectionForMouseDrag and the drag
/// autoscroll run the frame EventHandler's members.
pub(crate) fn RunPageAutoscrollAnimation<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    script_invocation: Option<
        &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    >,
    now: interaction_input::base::time::time::TimeTicks,
) -> Result<(), InteractionError> {
    let identity = source.embedding.FrameDomain().Identity();
    let registry = Rc::new_cyclic(|self_| BindingRegistry {
        script_invocation,
        root: source,
        listeners,
        input: None,
        packet: None,
        fragments: None,
        result: Rc::new(Cell::new(Default::default())),
        key: None,
        bindings: Default::default(),
        error: Default::default(),
        self_: self_.clone(),
    });
    let _cleanup = RegistryCleanup(registry.clone());
    let binding = registry.Bind(&identity)?;
    binding
        .handler
        .MouseEventManager()
        .AnimateAutoscroll(&*registry, now);
    registry.Finish()
}
