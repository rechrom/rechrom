//! The generated interfaces of this area (`idl`): their registration
//! entries, the receiver checks (Blink's WrapperTypeInfo check of the
//! generated callbacks) and the selection of each interface's native
//! implementation. The facade registers `INTERFACES` and, for a member a
//! registered interface declares, calls `Dispatch` with the most derived
//! declaring interface the receiver implements (as it does for
//! `webapi_dom::bindings`), ahead of its hand-written Event members.
//!
//! What the generated members need from the facade arrives through two
//! ports beside `script_event::ScriptEventHost`: `EventBindingHost` (the
//! realm's Event wrapper table, CustomEvent's traced detail and the
//! Window's time origin) and `EventTargetBindingHost` (the listener
//! records, which the facade owns with its listener-target table and
//! AbortSignal).

use std::cell::RefCell;
use std::rc::Rc;

use interaction::events::EventTimeStampContext;
use javascript::javascript_runtime::{
    HostObjectId, HostObjectRef, HostResult, HostValue, JavaScriptFunction,
};
use webapi_bindings::idl::{IDLOperation, IDLResult};

use crate::bound_events::BoundEvents;
use crate::event_target_binding::EventTargetBinding;
use crate::script_event::ScriptEventHost;
use crate::script_event_binding::ScriptEventBinding;

pub use crate::idl::{BOOTSTRAP_SOURCE, INTERFACES};

/// One member of this area's generated interfaces on wrapper `receiver`:
/// the most derived interface of the realm's `registry` that this area
/// registered, that declares `member` and that the receiver implements
/// answers it (Blink installs a member once, on its declaring interface).
/// `None` when no such interface binds it for this receiver, or its native
/// implementation declined; the hand-written Event members then answer.
pub fn DispatchMostDerived<H: EventBindingHost + EventTargetBindingHost + ?Sized>(
    registry: &webapi_bindings::idl::IDLRegistry,
    host: &mut H,
    receiver: HostObjectId,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let interface = registry
        .MostDerivedDeclaring(member, |entry| {
            (INTERFACES.iter().any(|own| own.name == entry.name)
                || (H::WEB_ANIMATIONS && crate::idl::WEB_ANIMATIONS_INTERFACES
                    .iter().any(|own| own.name == entry.name)))
                && Implements(entry.name, &*host, receiver)
        })?
        .name;
    Dispatch(interface, host, receiver, operation, member, arguments).filter(|result| result.handled)
}

/// What the generated Event-family interfaces need beyond
/// `ScriptEventHost`. The facade implements it.
pub trait EventBindingHost: ScriptEventHost {
    /// Include the optional playback event binding in native dispatch.
    const WEB_ANIMATIONS: bool = false;

    fn UsesMetaAccelerator(&self) -> bool;
    /// The realm's Event wrapper table (the facade's `DOMServices::events`).
    fn BoundEvents(&self) -> &RefCell<BoundEvents>;
    /// CustomEvent::detail_ of Event wrapper `event` (custom_event.cc:
    /// 67-72): null when empty. `None` when `event` is not a CustomEvent.
    fn CustomEventDetail(&self, event: HostObjectId) -> Option<HostValue>;
    /// Makes `event` a CustomEvent and retains `detail` as its traced
    /// detail_ (custom_event.cc:43-51, 63-64).
    fn SetCustomEventDetail(&mut self, event: HostObjectId, detail: HostValue);
    /// The Window's performance time origin and clamping for
    /// Event::timeStamp (event.cc:376-394; WindowPerformance). `None`
    /// before the Window binds its performance (timeStamp is then 0).
    fn TimeStampContext(&self) -> Option<Rc<dyn EventTimeStampContext>>;
    /// StaticRange::Create of `range` (static_range.cc:20-27): a new
    /// StaticRange wrapper of the DOM area (InputEvent.getTargetRanges).
    fn StaticRangeValue(&self, range: dom::DOMStaticRange) -> HostObjectRef;
    /// The boundaries of StaticRange wrapper `range` (InputEventInit's
    /// targetRanges); `None` when it is no StaticRange.
    fn StaticRangeBoundaries(&self, range: HostObjectRef) -> Option<dom::DOMStaticRange>;
    /// The DataTransfer-family interface (`data_transfer::
    /// DATA_TRANSFER_INTERFACES`) wrapper `receiver` implements.
    fn DataTransferInterface(&self, receiver: HostObjectId) -> Option<&'static str>;
    /// The Window store's wrapper of a Touch (`touch::NativeTouch`, one per
    /// Touch owner).
    fn TouchValue(&self, touch: interaction::events::TouchRef) -> HostValue;
    /// The Touch a `Touch` wrapper binds (V8Touch::ToWrappable); `None` for
    /// any other value.
    fn TouchFromValue(&self, value: &HostValue) -> Option<interaction::events::TouchRef>;
    /// The Window store's wrapper of TouchList `list`, traced from Event
    /// wrapper `event` at `slot` (TouchEvent::Trace).
    fn EventTouchListValue(
        &self,
        event: HostObjectId,
        slot: u64,
        list: interaction::events::TouchListRef,
    ) -> HostValue;
}

/// The resolved listener options of addEventListener
/// (AddEventListenerOptionsResolved, event_target.cc:533-564): `once`,
/// `passive` and `signal` are set only when the dictionary has them.
#[derive(Clone, Default)]
pub struct ListenerOptions {
    pub capture: bool,
    pub once: Option<bool>,
    pub passive: Option<bool>,
    /// The `signal` member as it crossed (a wrapper id, or a retained
    /// native reference lending its AbortSignal); the facade checks the
    /// AbortSignal brand on its native owner.
    pub signal: Option<HostValue>,
}

/// The EventTarget listener records the generated EventTarget members
/// reach. The facade implements it over its listener-target table.
pub trait EventTargetBindingHost {
    /// Whether wrapper `receiver` is an EventTarget (a Node, the Window or
    /// a generic / AbortSignal target).
    fn IsEventTarget(&self, receiver: HostObjectId) -> bool;
    /// `new EventTarget()`: a generic EventTarget (EventTarget::Create).
    fn CreateEventTarget(&mut self) -> IDLResult<HostObjectRef>;
    /// EventTarget::addEventListener with resolved options
    /// (event_target.cc:575-600).
    fn AddEventListener(
        &mut self,
        receiver: HostObjectId,
        event_type: &str,
        listener: JavaScriptFunction,
        options: ListenerOptions,
    ) -> IDLResult<()>;
    /// EventTarget::removeEventListener (event_target.cc:760-772).
    fn RemoveEventListener(
        &mut self,
        receiver: HostObjectId,
        event_type: &str,
        listener: JavaScriptFunction,
        capture: bool,
    ) -> IDLResult<()>;
}

/// Whether wrapper `receiver` implements the generated interface
/// `interface` (the most derived Event interface is the translated
/// Event's own: event.h IsUIEvent / IsMouseEvent / IsKeyboardEvent /
/// IsInputEvent; a CustomEvent is a wrapper with a detail_).
pub fn Implements<H: EventBindingHost + EventTargetBindingHost + ?Sized>(
    interface: &str,
    host: &H,
    receiver: HostObjectId,
) -> bool {
    if interface == "EventTarget" {
        return host.IsEventTarget(receiver);
    }
    if interface == "CustomEvent" {
        return host.CustomEventDetail(receiver).is_some();
    }
    // The DataTransfer family: native objects of the Window store.
    if crate::data_transfer::DATA_TRANSFER_INTERFACES.contains(&interface) {
        return host.DataTransferInterface(receiver) == Some(interface);
    }
    let Some(native) = host.NativeEvent(receiver) else {
        return false;
    };
    let owner = native.borrow();
    match interface {
        "Event" => true,
        "UIEvent" => owner.IsUIEvent(),
        // V8MouseEvent::HasInstance checks the wrapper type chain: the
        // wrappers of PointerEvent, WheelEvent and DragEvent
        // (DEFINE_WRAPPERTYPEINFO in pointer_event.h:19, wheel_event.h,
        // drag_event.h) inherit MouseEvent's, although their
        // Event::IsMouseEvent() is false (pointer_event.cc:100-108 answers
        // true only for click / auxclick / contextmenu; WheelEvent and
        // DragEvent answer false). A pointerover's relatedTarget is
        // MouseEvent.relatedTarget on that receiver.
        "MouseEvent" => {
            owner.IsMouseEvent()
                || owner.IsPointerEvent()
                || owner.IsWheelEvent()
                || owner.IsDragEvent()
        }
        // pointer_event.h:145-148 DowncastTraits<PointerEvent>
        // (IsPointerEvent).
        "PointerEvent" => owner.IsPointerEvent(),
        "KeyboardEvent" => owner.IsKeyboardEvent(),
        // wheel_event.h / composition_event.h / drag_event.h /
        // clipboard_event.h / touch_event.h DowncastTraits (IsWheelEvent,
        // IsCompositionEvent, IsDragEvent, IsClipboardEvent, IsTouchEvent).
        "WheelEvent" => owner.IsWheelEvent(),
        "CompositionEvent" => owner.IsCompositionEvent(),
        "DragEvent" => owner.IsDragEvent(),
        "ClipboardEvent" => owner.IsClipboardEvent(),
        "TouchEvent" => owner.IsTouchEvent(),
        // before_unload_event.h DowncastTraits (IsBeforeUnloadEvent).
        "BeforeUnloadEvent" => owner.IsBeforeUnloadEvent(),
        // No Is* predicate: the V8 type check compares the wrapper type,
        // which InterfaceName() names.
        "TextEvent"
        | "SubmitEvent"
        | "StorageEvent"
        | "CloseEvent"
        | "CommandEvent"
        | "SecurityPolicyViolationEvent"
        | "SnapEvent"
        | "PageRevealEvent"
        | "PageSwapEvent"
        | "ContentVisibilityAutoStateChangeEvent" => owner.InterfaceName() == interface,
        "InputEvent" => owner.IsInputEvent(),
        // focus_event.h:83-86 DowncastTraits<FocusEvent> (IsFocusEvent).
        "FocusEvent" => owner.IsFocusEvent(),
        // ToggleEvent has no Is* predicate; its V8 type check compares the
        // wrapper type, which InterfaceName() names (toggle_event.cc).
        "ToggleEvent" => owner.InterfaceName() == interface,
        // Blink's DowncastTraits for these subclasses compare
        // InterfaceName() (hash_change_event.h:89-94 and the generated
        // V8 type checks of progress / media query list / page transition
        // events).
        "ProgressEvent"
        | "MediaQueryListEvent"
        | "PageTransitionEvent"
        | "HashChangeEvent"
        | "AnimationPlaybackEvent"
        // transition_event.h / animation_event.h: no Is* predicate; the V8
        // type check compares the wrapper type InterfaceName() names.
        | "TransitionEvent"
        | "AnimationEvent" => {
            owner.InterfaceName() == interface
        }
        _ => false,
    }
}

/// Document::createEvent (document.cc:6725-6747): the event of the
/// EventFactory interface `event_type` names (ASCII case-insensitively,
/// the DOM Standard's legacy names), uninitialized and untrusted; an
/// interface this realm cannot create natively answers its Event base. A
/// name no factory knows (and TouchEvent, whose feature detection is off)
/// throws NotSupportedError.
pub fn CreateEventForDocument<H: EventBindingHost + ?Sized>(
    host: &mut H,
    event_type: &str,
) -> HostResult {
    let interface = match event_type.to_ascii_lowercase().as_str() {
        "event" | "events" | "htmlevents" | "svgevents" | "devicemotionevent"
        | "deviceorientationevent" | "hashchangeevent" | "messageevent" => "Uninitialized",
        // The core EventFactory's Create() of each interface: an
        // uninitialized Event of that class (`ui_event_interfaces`).
        name @ ("beforeunloadevent" | "compositionevent" | "dragevent" | "focusevent"
        | "keyboardevent" | "storageevent" | "textevent") => {
            let interface = match name {
                "beforeunloadevent" => "BeforeUnloadEvent",
                "compositionevent" => "CompositionEvent",
                "dragevent" => "DragEvent",
                "focusevent" => "FocusEvent",
                "keyboardevent" => "KeyboardEvent",
                "storageevent" => "StorageEvent",
                _ => "TextEvent",
            };
            let event = crate::script_event_binding::CreateUninitializedEvent(&*host, interface)
                .expect("EventFactory interface");
            let id = host.BindEvent(event);
            return webapi_bindings::host_result::value(HostValue::Object(HostObjectRef { id }));
        }
        "customevent" => "CustomEvent",
        "uievent" | "uievents" => "UIEvent",
        "mouseevent" | "mouseevents" => "MouseEvent",
        _ => {
            return webapi_bindings::dom_exception::DOMExceptionRecord(
                "NotSupportedError",
                &format!("The provided event type ('{event_type}') is invalid."),
            )
        }
    };
    let created = crate::script_event::CreateScriptEvent(
        host,
        &[
            HostValue::String(if interface == "CustomEvent" { "Uninitialized".into() } else { interface.into() }),
            HostValue::String(String::new()),
        ],
    );
    if interface == "CustomEvent" {
        if let HostValue::Object(event) = &created.value {
            host.SetCustomEventDetail(event.id, HostValue::Null(Default::default()));
        }
    }
    created
}

/// Dispatch `member` of the generated interface `interface` on wrapper
/// `receiver` (0 for a constructor), which implements it. `None` when the
/// interface binds no such member for `operation`; an
/// `IDLException::NotImplemented` member answers "unhandled".
pub fn Dispatch<H: EventBindingHost + EventTargetBindingHost + ?Sized>(
    interface: &str,
    host: &mut H,
    receiver: HostObjectId,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    use crate::idl;
    if interface == "EventTarget" {
        let mut binding = EventTargetBinding::new(host, receiver);
        return idl::DispatchEventTarget(&mut binding, operation, member, arguments);
    }
    // Touch / TouchList wrappers are the Window store's (`touch`): their
    // members run on the store (`data_transfer::PrepareDataTransferMember`);
    // only `new Touch(init)` resolves its target here.
    if interface == "Touch" || interface == "TouchList" {
        if interface != "Touch" || operation != IDLOperation::Construct {
            return None;
        }
        let mut binding = crate::touch::TouchConstructor { host };
        return idl::DispatchTouch(&mut binding, operation, member, arguments);
    }
    let mut binding = ScriptEventBinding::new(host, receiver);
    match interface {
        "Event" => idl::DispatchEvent(&mut binding, operation, member, arguments),
        "CustomEvent" => idl::DispatchCustomEvent(&mut binding, operation, member, arguments),
        "UIEvent" => idl::DispatchUIEvent(&mut binding, operation, member, arguments),
        "MouseEvent" => idl::DispatchMouseEvent(&mut binding, operation, member, arguments),
        "PointerEvent" => idl::DispatchPointerEvent(&mut binding, operation, member, arguments),
        "KeyboardEvent" => idl::DispatchKeyboardEvent(&mut binding, operation, member, arguments),
        "ProgressEvent" => idl::DispatchProgressEvent(&mut binding, operation, member, arguments),
        "MediaQueryListEvent" => {
            idl::DispatchMediaQueryListEvent(&mut binding, operation, member, arguments)
        }
        "PageTransitionEvent" => {
            idl::DispatchPageTransitionEvent(&mut binding, operation, member, arguments)
        }
        "HashChangeEvent" => idl::DispatchHashChangeEvent(&mut binding, operation, member, arguments),
        "AnimationPlaybackEvent" if H::WEB_ANIMATIONS => {
            idl::DispatchAnimationPlaybackEvent(&mut binding, operation, member, arguments)
        }
        "TransitionEvent" => {
            idl::DispatchTransitionEvent(&mut binding, operation, member, arguments)
        }
        "AnimationEvent" => idl::DispatchAnimationEvent(&mut binding, operation, member, arguments),
        "InputEvent" => idl::DispatchInputEvent(&mut binding, operation, member, arguments),
        "FocusEvent" => idl::DispatchFocusEvent(&mut binding, operation, member, arguments),
        "ToggleEvent" => idl::DispatchToggleEvent(&mut binding, operation, member, arguments),
        "WheelEvent" => idl::DispatchWheelEvent(&mut binding, operation, member, arguments),
        "CompositionEvent" => {
            idl::DispatchCompositionEvent(&mut binding, operation, member, arguments)
        }
        "DragEvent" => idl::DispatchDragEvent(&mut binding, operation, member, arguments),
        "ClipboardEvent" => idl::DispatchClipboardEvent(&mut binding, operation, member, arguments),
        "SubmitEvent" => idl::DispatchSubmitEvent(&mut binding, operation, member, arguments),
        "TextEvent" => idl::DispatchTextEvent(&mut binding, operation, member, arguments),
        "TouchEvent" => idl::DispatchTouchEvent(&mut binding, operation, member, arguments),
        "StorageEvent" => idl::DispatchStorageEvent(&mut binding, operation, member, arguments),
        "CloseEvent" => idl::DispatchCloseEvent(&mut binding, operation, member, arguments),
        "BeforeUnloadEvent" => {
            idl::DispatchBeforeUnloadEvent(&mut binding, operation, member, arguments)
        }
        "CommandEvent" => idl::DispatchCommandEvent(&mut binding, operation, member, arguments),
        "SecurityPolicyViolationEvent" => {
            idl::DispatchSecurityPolicyViolationEvent(&mut binding, operation, member, arguments)
        }
        "SnapEvent" => idl::DispatchSnapEvent(&mut binding, operation, member, arguments),
        "PageRevealEvent" => {
            idl::DispatchPageRevealEvent(&mut binding, operation, member, arguments)
        }
        "PageSwapEvent" => idl::DispatchPageSwapEvent(&mut binding, operation, member, arguments),
        "ContentVisibilityAutoStateChangeEvent" => idl::DispatchContentVisibilityAutoStateChangeEvent(
            &mut binding,
            operation,
            member,
            arguments,
        ),
        _ => None,
    }
}
