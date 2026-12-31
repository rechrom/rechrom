//! The Window's supplements that live in its wrapper store, each created on
//! the first read of its [SameObject] attribute and rooted for the
//! context's lifetime (the Window, Navigator or Screen traces it):
//!
//! - VisualViewport (Chromium core/frame/dom_visual_viewport.cc at
//!   6c1d401f): `window.visualViewport`, a native EventTarget.
//! - ScreenOrientation (modules/screen_orientation/screen_orientation.cc):
//!   `screen.orientation`, a native EventTarget.
//! - NetworkInformation (modules/netinfo/network_information.cc):
//!   `navigator.connection`, a native EventTarget.
//! - UserActivation (core/frame/user_activation.cc):
//!   `navigator.userActivation`, live over the frame's user activation.
//!
//! The Page facts a member reads (the layout viewport's scroll offset and
//! visible size, the frame's user activation) are taken by the facade when
//! it prepares the call ([`SupplementFacts`]), as the Blink members read
//! the frame and its view at call time. Known gaps: no VisualViewport
//! scrollend event and no
//! orientation or network change; Rechrom has no network quality estimator
//! (NetworkStateNotifier without an estimate: "4g", rtt 0, downlink 10).

use crate::idl::{
    EffectiveConnectionType, NetworkInformationImpl, OrientationLockType, OrientationType,
    ScreenOrientationImpl, UserActivationImpl, VisualViewportImpl,
};
use crate::viewport::WindowViewport;
use crate::window_members::{WindowAreaStore, WINDOW_OWNED_ROOT};
use interaction::events::EventTarget;
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostCall, HostContinuation, HostObjectTraceChange as C, HostResult, HostValue,
    JavaScriptExceptionKind,
};
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use webapi_bindings::idl::{IDLException, IDLOperation, IDLResult};
use webapi_bindings::wrapper_store::{GeneratedCall, NativeObjectStore};

// screen.h:48-52 and local_dom_window.cc:1211-1220. Screen is the
// Window's persistent EventTarget. Keep its existing Window object id, so
// its geometry, orientation and inherited members share one receiver.
struct Screen(Rc<EventTarget>);

impl ScriptNativeObject for Screen {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "Screen"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        Some(self.0.clone())
    }
}

/// LocalDOMWindow::screen creates the object on first read. StoreAt
/// registers its listener target with the same hooks as the supplements.
pub fn ScreenWrapper<S: WindowAreaStore>(store: &S) -> Option<HostValue> {
    use crate::window_objects::SCREEN;
    if store.IsContextDestroyed() {
        return None;
    }
    if NativeObjectStore::ScriptObject(store, SCREEN).is_none() {
        let target = WindowAreaStore::CreateEventTarget(store, SCREEN);
        NativeObjectStore::StoreAt(store, SCREEN, Rc::new(Screen(target)));
        NativeObjectStore::Publish(store, vec![C::Root {
            id: SCREEN,
            reason: WINDOW_OWNED_ROOT,
            rooted: true,
        }]);
    }
    Some(HostValue::Object(javascript::javascript_runtime::HostObjectRef { id: SCREEN }))
}

/// One of the Window's supplements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowSupplement {
    VisualViewport,
    ScreenOrientation,
    NetworkInformation,
    UserActivation,
}

impl WindowSupplement {
    /// Its interface (the wrapper's prototype, ScriptInterfaceName).
    pub fn InterfaceName(self) -> &'static str {
        match self {
            Self::VisualViewport => "VisualViewport",
            Self::ScreenOrientation => "ScreenOrientation",
            Self::NetworkInformation => "NetworkInformation",
            Self::UserActivation => "UserActivation",
        }
    }
    fn FromInterface(interface: &str) -> Option<Self> {
        Some(match interface {
            "VisualViewport" => Self::VisualViewport,
            "ScreenOrientation" => Self::ScreenOrientation,
            "NetworkInformation" => Self::NetworkInformation,
            "UserActivation" => Self::UserActivation,
            _ => return None,
        })
    }
}

/// A supplement's native object: an EventTarget for VisualViewport,
/// ScreenOrientation and NetworkInformation (Blink's EventTarget
/// subclasses), none for UserActivation.
pub struct SupplementObject {
    kind: WindowSupplement,
    target: Option<Rc<EventTarget>>,
}

impl ScriptNativeObject for SupplementObject {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        self.kind.InterfaceName()
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        self.target.clone()
    }
}

/// The Window's supplements, created on first read.
#[derive(Default)]
pub struct WindowSupplementState {
    objects: RefCell<Vec<Rc<SupplementObject>>>,
}

/// DOMVisualViewport values relative to the layout viewport, in CSS pixels.
#[derive(Clone, Copy, Debug)]
pub struct VisualViewportGeometry {
    pub offset_left: f64,
    pub offset_top: f64,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}

/// The visual viewport and the layout viewport's web-exposed scroll offset.
#[derive(Clone, Copy, Debug, Default)]
pub struct VisualViewportFacts {
    /// The layout viewport's web-exposed scroll offset in CSS pixels
    /// (pageLeft / pageTop without a pinch-zoomed visual viewport).
    pub geometry: Option<VisualViewportGeometry>,
    pub page_left: f64,
    pub page_top: f64,
    /// VisualViewport::Width / Height (VisibleWidthCSSPx: the visible rect
    /// excluding scrollbars), when the Page answered them; the Window's
    /// viewport size otherwise.
    pub width: Option<f64>,
    pub height: Option<f64>,
}

/// The frame's user activation at the call (LocalFrame::
/// HasTransientUserActivation / HasStickyUserActivation).
#[derive(Clone, Copy, Debug, Default)]
pub struct UserActivationFacts {
    pub is_active: bool,
    pub has_been_active: bool,
}

/// The Page facts one supplement member reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct SupplementFacts {
    pub visual_viewport: VisualViewportFacts,
    pub user_activation: UserActivationFacts,
}

fn IllegalInvocation() -> HostResult {
    HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation")
}

/// The supplement `kind` of the Window's store: its one wrapper, created
/// and rooted on first read ([SameObject]). `None` until the store's
/// namespace exists and after teardown.
pub fn Wrapper<S: WindowAreaStore>(store: &S, kind: WindowSupplement) -> Option<HostValue> {
    if store.IsContextDestroyed() || !store.HasNamespace() {
        return None;
    }
    let state = &store.WindowState().supplements;
    let existing = state.objects.borrow().iter().find(|object| object.kind == kind).cloned();
    let object = match existing {
        Some(object) => object,
        None => {
            let id = NativeObjectStore::Allocate(store);
            let target = match kind {
                WindowSupplement::UserActivation => None,
                _ => Some(WindowAreaStore::CreateEventTarget(store, id)),
            };
            let object = Rc::new(SupplementObject { kind, target });
            NativeObjectStore::StoreAt(store, id, object.clone());
            state.objects.borrow_mut().push(object.clone());
            // The Window (Navigator, Screen) traces the supplement: its
            // wrapper is a root for the context's lifetime.
            NativeObjectStore::Publish(
                store,
                vec![C::Root {
                    id,
                    reason: WINDOW_OWNED_ROOT,
                    rooted: true,
                }],
            );
            object
        }
    };
    let id = NativeObjectStore::EnsureObject(store, object);
    Some(store.NativeValue(id))
}

/// ExecutionContext teardown releases the supplements' roots.
pub fn ContextDestroyed<S: WindowAreaStore>(store: &S) {
    let objects = store.WindowState().supplements.objects.borrow().clone();
    let roots = objects
        .iter()
        .filter_map(|object| store.WrapperId(object.ScriptIdentity()))
        .map(|id| C::Root {
            id,
            reason: WINDOW_OWNED_ROOT,
            rooted: false,
        })
        .collect::<Vec<_>>();
    if !roots.is_empty() {
        NativeObjectStore::Publish(store, roots);
    }
}

/// The supplement bound to wrapper `id`.
fn SupplementOf<S: WindowAreaStore>(store: &S, id: u64) -> Option<WindowSupplement> {
    let object: Rc<dyn Any> = NativeObjectStore::ScriptObject(store, id)?;
    object.downcast::<SupplementObject>().ok().map(|object| object.kind)
}

/// Whether wrapper `receiver` implements `interface`, when it is one of the
/// Window's supplements (`None` otherwise). EventTarget is the events
/// area's brand check.
pub fn Implements<S: WindowAreaStore>(store: &S, receiver: u64, interface: &str) -> Option<bool> {
    let kind = WindowSupplement::FromInterface(interface)?;
    Some(SupplementOf(store, receiver) == Some(kind))
}

/// One generated member call on a supplement wrapper.
pub struct SupplementCall {
    pub supplement: WindowSupplement,
    receiver: u64,
    operation: IDLOperation,
    member: String,
    arguments: Vec<HostValue>,
}

/// The generated getter or operation (`GeneratedCall`) of a supplement's
/// interface whose receiver is that supplement's wrapper. `local` resolves
/// a receiver to its wrapper id in the store's namespace.
pub fn ReadSupplementCall<S: WindowAreaStore>(
    store: &S,
    call: &HostCall<'_>,
    local: &dyn Fn(&HostValue) -> Option<u64>,
) -> Option<SupplementCall> {
    let (receiver, supplement, operation, member, arguments): (
        &HostValue,
        WindowSupplement,
        IDLOperation,
        &str,
        &[HostValue],
    ) = match GeneratedCall::Read(call)? {
        GeneratedCall::Getter {
            receiver,
            interface,
            member,
        } => (
            receiver,
            WindowSupplement::FromInterface(interface)?,
            IDLOperation::Get,
            member,
            &[],
        ),
        // ScreenOrientation's operations are its only ones.
        GeneratedCall::Operation {
            receiver,
            member,
            arguments,
        } if matches!(member, "lock" | "unlock") => (
            receiver,
            WindowSupplement::ScreenOrientation,
            IDLOperation::Call,
            member,
            arguments,
        ),
        _ => return None,
    };
    let id = local(receiver)?;
    if SupplementOf(store, id)? != supplement {
        return None;
    }
    Some(SupplementCall {
        supplement,
        receiver: id,
        operation,
        member: member.to_owned(),
        arguments: arguments.to_vec(),
    })
}

/// Run `call` with the Page `facts` the facade took when it prepared it.
pub fn PrepareSupplementMember<S: WindowAreaStore>(
    store: &Rc<S>,
    call: SupplementCall,
    facts: SupplementFacts,
) -> HostContinuation {
    let owner = store.clone();
    Box::new(move |_| {
        if SupplementOf(&*owner, call.receiver) != Some(call.supplement) {
            return IllegalInvocation();
        }
        let viewport = owner.WindowState().MediaViewport();
        let (operation, member, arguments) = (call.operation, call.member.as_str(), &call.arguments[..]);
        let result = match call.supplement {
            WindowSupplement::VisualViewport => crate::idl::DispatchVisualViewport(
                &mut VisualViewportBinding {
                    facts: facts.visual_viewport,
                    viewport: &viewport,
                },
                operation,
                member,
                arguments,
            ),
            WindowSupplement::ScreenOrientation => crate::idl::DispatchScreenOrientation(
                &mut ScreenOrientationBinding { viewport: &viewport },
                operation,
                member,
                arguments,
            ),
            WindowSupplement::NetworkInformation => crate::idl::DispatchNetworkInformation(
                &mut NetworkInformationBinding,
                operation,
                member,
                arguments,
            ),
            WindowSupplement::UserActivation => crate::idl::DispatchUserActivation(
                &mut UserActivationBinding {
                    facts: facts.user_activation,
                },
                operation,
                member,
                arguments,
            ),
        };
        result.filter(|result| result.handled).unwrap_or_else(IllegalInvocation)
    })
}

/// Deliver to an existing wrapper only. No binding or store borrow may be
/// held while JavaScript reads the new viewport from an event handler.
pub fn DispatchVisualViewportEvents<S: WindowAreaStore>(
    store: &S,
    runtime: &mut dyn javascript::javascript_runtime::JavaScriptHostRuntime,
    resize: bool,
    scroll: bool,
) {
    use interaction::events::{Event, EventRef};
    let target = store.WindowState().supplements.objects.borrow().iter()
        .find(|object| object.kind == WindowSupplement::VisualViewport)
        .and_then(|object| object.EventTarget());
    let (Some(target), Some(clock)) = (target, store.Clock()) else { return };
    if target.GetExecutionContext().is_none() {
        return;
    }
    store.WithEventInvocation(runtime, &mut |invoker| {
        for (pending, name) in [(resize, "resize"), (scroll, "scroll")] {
            if pending {
                let event = EventRef::new(Event::CreateWithType(name, clock.as_ref()));
                event.borrow_mut().BaseEventMut().SetTrusted(true);
                target.DispatchEventInternalWithTarget(&event, target.clone(), Some(invoker));
            }
        }
    });
}

/// DOMVisualViewport of the Window's frame.
struct VisualViewportBinding<'a> {
    facts: VisualViewportFacts,
    viewport: &'a WindowViewport,
}

impl VisualViewportImpl for VisualViewportBinding<'_> {
    // dom_visual_viewport.cc offsetLeft / offsetTop: the visual viewport's
    // offset in the layout viewport, including keyboard avoidance.
    fn offsetLeft(&self) -> IDLResult<f64> {
        Ok(self.facts.geometry.map_or(0., |g| g.offset_left))
    }
    fn offsetTop(&self) -> IDLResult<f64> {
        Ok(self.facts.geometry.map_or(0., |g| g.offset_top))
    }
    // dom_visual_viewport.cc pageLeft / pageTop: the layout viewport's
    // web-exposed scroll offset (after UpdateStyleAndLayout) plus the visual
    // viewport's own, unzoomed.
    fn pageLeft(&self) -> IDLResult<f64> {
        Ok(self.facts.page_left + self.offsetLeft()?)
    }
    fn pageTop(&self) -> IDLResult<f64> {
        Ok(self.facts.page_top + self.offsetTop()?)
    }
    // dom_visual_viewport.cc width / height: VisualViewport::Width / Height
    // (the visible size excluding scrollbars, in CSS pixels).
    fn width(&self) -> IDLResult<f64> {
        let layout = self.facts.width.unwrap_or(self.viewport.width);
        Ok(self.facts.geometry.map_or(layout, |g| g.width.min(layout) / g.scale))
    }
    fn height(&self) -> IDLResult<f64> {
        let layout = self.facts.height.unwrap_or(self.viewport.height);
        Ok(self.facts.geometry.map_or(layout, |g| g.height.min(layout) / g.scale))
    }
    // dom_visual_viewport.cc scale: ScaleForVisualViewport, 1 without
    // pinch zoom.
    fn scale(&self) -> IDLResult<f64> {
        Ok(self.facts.geometry.map_or(1., |g| g.scale))
    }
}

/// ScreenOrientation uses the same current display as Screen.
struct ScreenOrientationBinding<'a> {
    viewport: &'a WindowViewport,
}

impl ScreenOrientationImpl for ScreenOrientationBinding<'_> {
    fn angle(&self) -> IDLResult<u16> {
        Ok(self.viewport.ScreenInfo().orientation_angle)
    }
    fn r#type(&self) -> IDLResult<OrientationType> {
        use display_values::Orientation;
        Ok(match self.viewport.ScreenInfo().orientation() {
            Orientation::PortraitPrimary => OrientationType::PortraitPrimary,
            Orientation::PortraitSecondary => OrientationType::PortraitSecondary,
            Orientation::LandscapePrimary => OrientationType::LandscapePrimary,
            Orientation::LandscapeSecondary => OrientationType::LandscapeSecondary,
        })
    }
    // ScreenOrientation::lock: the browser's ScreenOrientationProvider has
    // no orientation lock on a desktop screen, so the lock callback's
    // OnError rejects with kErrorNotAvailable's NotSupportedError
    // (screen_orientation_controller.cc).
    fn lock(&mut self, _orientation: OrientationLockType) -> IDLResult<HostValue> {
        Err(IDLException::DOM(
            "NotSupportedError",
            "screen.orientation.lock() is not available on this device.",
        ))
    }
    // ScreenOrientation::unlock: nothing is locked.
    fn unlock(&mut self) -> IDLResult<()> {
        Ok(())
    }
}

/// NetworkInformation over a NetworkStateNotifier without a network
/// quality estimate.
struct NetworkInformationBinding;

impl NetworkInformationImpl for NetworkInformationBinding {
    // network_information.cc EffectiveConnectionTypeToEnum: an unknown
    // effective type is "4g".
    fn effectiveType(&self) -> IDLResult<EffectiveConnectionType> {
        Ok(EffectiveConnectionType::V4g)
    }
    // NetworkStateNotifier::RoundRtt: an unavailable RTT is the fastest
    // value, 0.
    fn rtt(&self) -> IDLResult<u64> {
        Ok(0)
    }
    // NetworkStateNotifier::RoundMbps: unavailable throughput is the
    // fastest value, kMaxDownlinkKbps (10 Mbps).
    fn downlink(&self) -> IDLResult<f64> {
        Ok(10.0)
    }
    // NetworkInformation::saveData: the Save-Data preference is off.
    fn saveData(&self) -> IDLResult<bool> {
        Ok(false)
    }
}

/// UserActivation::CreateLive(window): reads the frame's state at the call.
struct UserActivationBinding {
    facts: UserActivationFacts,
}

impl UserActivationImpl for UserActivationBinding {
    // user_activation.cc hasBeenActive: LocalFrame::HasStickyUserActivation.
    fn hasBeenActive(&self) -> IDLResult<bool> {
        Ok(self.facts.has_been_active)
    }
    // user_activation.cc isActive: LocalFrame::HasTransientUserActivation.
    fn isActive(&self) -> IDLResult<bool> {
        Ok(self.facts.is_active)
    }
}
