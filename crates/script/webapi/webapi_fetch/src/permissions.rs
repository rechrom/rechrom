//! The Permissions API behind the generated `PermissionsImpl` and
//! `PermissionStatusImpl` (idl/permissions.idl, permission_status.idl,
//! permission_descriptor.idl; Chromium modules/permissions/permissions.cc,
//! permission_status.cc and permission_utils.cc at 6c1d401f).
//!
//! Permissions.query parses its descriptor as ParsePermissionDescriptor
//! does (the PermissionName enum, the per-name descriptor checks and the
//! names whose runtime feature is off) and asks the permission service,
//! whose reply resolves the promise with a new PermissionStatus in a later
//! Window task (PermissionService::HasPermission's mojo reply).
//!
//! Rechrom has no permission prompt or content-settings store: the
//! permission service answers each permission's default state, as a fresh
//! Chrome profile's PermissionContexts do (DefaultPermissionState): the
//! powerful features that need a prompt answer "prompt"; clipboard-write,
//! the motion sensors, background-sync, screen-wake-lock and
//! payment-handler, which Chrome allows by default, "granted";
//! periodic-background-sync (an installed web app only) "denied". In an
//! insecure context every permission that requires a secure origin
//! (PermissionUtil::IsSecureContextRequired) answers "denied". No state
//! ever changes, so a PermissionStatus never fires `change`.

use crate::idl::{self, PermissionState, PermissionStatusImpl, PermissionsImpl};
use crate::script_tasks::{NewResolver, Settle};
use crate::window_fetch::{WindowFetch, WindowFetchStore};
use interaction::events::EventTarget;
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptHostRuntime,
};
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

/// The interfaces this module binds.
pub fn IsPermissions(interface: &str) -> bool {
    matches!(interface, "Permissions" | "PermissionStatus")
}

/// Permissions: the Window's `navigator.permissions`.
pub struct Permissions;

impl ScriptNativeObject for Permissions {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "Permissions"
    }
}

/// PermissionStatus: a queried permission's name (PermissionNameToString of
/// the mojom name) and state, an EventTarget for `change`.
pub struct PermissionStatus {
    target: Rc<EventTarget>,
    name: &'static str,
    state: PermissionState,
}

impl ScriptNativeObject for PermissionStatus {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "PermissionStatus"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        Some(self.target.clone())
    }
}

/// The Window's Permissions state.
#[derive(Default)]
pub struct PermissionsState {
    permissions: RefCell<Option<Rc<Permissions>>>,
}

impl PermissionsState {
    /// The Permissions, once created.
    pub(crate) fn Existing(&self) -> Option<Rc<Permissions>> {
        self.permissions.borrow().clone()
    }
    /// The Window's one Permissions (NavigatorPermissions::permissions).
    pub(crate) fn Permissions(&self) -> Rc<Permissions> {
        self.permissions
            .borrow_mut()
            .get_or_insert_with(|| Rc::new(Permissions))
            .clone()
    }
}

/// mojom::blink::PermissionName of a parsed descriptor, as
/// PermissionNameToString spells it (permission_utils.cc), and whether
/// the permission needs a secure context.
pub(crate) struct Descriptor {
    pub(crate) mojom_name: &'static str,
    secure_only: bool,
}

/// PermissionStatus.state's IDL spelling.
pub(crate) fn PermissionStateName(state: PermissionState) -> &'static str {
    match state {
        PermissionState::Granted => "granted",
        PermissionState::Denied => "denied",
        PermissionState::Prompt => "prompt",
    }
}

/// The default state the permission service answers for `descriptor` in a
/// context whose secure-context state is `secure` (a Window's, or a
/// worker's from its creation params).
pub(crate) fn DefaultState(descriptor: &Descriptor, secure: bool) -> PermissionState {
    if descriptor.secure_only && !secure {
        return PermissionState::Denied;
    }
    match descriptor.mojom_name {
        "clipboard_write" | "sensors" | "background_sync" | "screen_wake_lock"
        | "payment_handler" => PermissionState::Granted,
        "periodic_background_sync" => PermissionState::Denied,
        _ => PermissionState::Prompt,
    }
}

/// SecurityContext::IsSecureContext of the Window's Document URL
/// (potentially trustworthy origins: https, wss, file, localhost and the
/// loopback addresses).
fn IsSecureContext(url: &str) -> bool {
    let Ok(url) = url::Url::parse(url) else {
        return false;
    };
    match url.scheme() {
        "https" | "wss" | "file" | "chrome" | "about" | "data" => true,
        _ => match url.host() {
            Some(url::Host::Domain(domain)) => {
                domain == "localhost" || domain.ends_with(".localhost")
            }
            Some(url::Host::Ipv4(address)) => address.is_loopback(),
            Some(url::Host::Ipv6(address)) => address.is_loopback(),
            None => false,
        },
    }
}

/// The receiver of one generated Permissions / PermissionStatus member.
pub struct PermissionsBinding<'a, S: WindowFetchStore> {
    pub store: &'a S,
    pub runtime: Option<&'a mut dyn JavaScriptHostRuntime>,
    pub receiver: u64,
}

impl<S: WindowFetchStore> PermissionsBinding<'_, S> {
    fn Runtime(&mut self) -> IDLResult<&mut dyn JavaScriptHostRuntime> {
        match self.runtime.as_deref_mut() {
            Some(runtime) => Ok(runtime),
            None => Err(IDLException::NotImplemented),
        }
    }
    fn Status(&self) -> IDLResult<Rc<PermissionStatus>> {
        crate::wrapper_store::NativeFromValue::<PermissionStatus>(
            self.store,
            &HostValue::Object(HostObjectRef { id: self.receiver }),
        )
        .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
}

/// A boolean dictionary member of the raw descriptor (the extended
/// descriptors' members: PushPermissionDescriptor.userVisibleOnly,
/// MidiPermissionDescriptor.sysex, ...), ToBoolean of its value.
fn BooleanMember(runtime: &mut dyn JavaScriptHostRuntime, raw: &HostValue, member: &str) -> IDLResult<bool> {
    let result = runtime.GetProperty(raw, member);
    if let Some(thrown) = crate::script_tasks::Thrown(runtime, &result) {
        return Err(IDLException::Script(webapi_bindings::idl::ScriptException {
            thrown: Some(thrown),
            exception: None,
        }));
    }
    Ok(runtime.ToBoolean(&result.value))
}

/// ParsePermissionDescriptor (permission_utils.cc): the
/// PermissionDescriptor conversion of `raw`, then the per-name checks.
/// Shared by the Window's and the workers' Permissions.query.
pub(crate) fn ParsePermissionDescriptor(
    runtime: &mut dyn JavaScriptHostRuntime,
    raw: &HostValue,
) -> IDLResult<Descriptor> {
    {
        const PREFIX: &str =
            "Failed to execute 'query' on 'Permissions': Failed to read the 'name' property from 'PermissionDescriptor'";
        if !runtime.IsObject(raw) {
            return Err(IDLException::TypeError(
                "Failed to execute 'query' on 'Permissions': The provided value is not of type 'PermissionDescriptor'."
                    .into(),
            ));
        }
        let name = runtime.GetProperty(raw, "name");
        if let Some(thrown) = crate::script_tasks::Thrown(runtime, &name) {
            return Err(IDLException::Script(webapi_bindings::idl::ScriptException {
                thrown: Some(thrown),
                exception: None,
            }));
        }
        if runtime.IsUndefined(&name.value) {
            return Err(IDLException::TypeError(format!("{PREFIX}: Required member is undefined.")));
        }
        let name = <idl::PermissionName as webapi_bindings::idl::FromIDLValue>::FromIDLValue(
            &match runtime.PrimitiveString(&name.value) {
                Some(units) => HostValue::String16(units),
                None => name.value.clone(),
            },
            &webapi_bindings::idl::IDLContext {
                interface: "Permissions",
                member: "query",
                operation: IDLOperation::Call,
                argument: 1,
                type_name: "PermissionName",
            },
        )?;
        use idl::PermissionName as N;
        let plain = |mojom_name: &'static str, secure_only: bool| -> IDLResult<Descriptor> {
            Ok(Descriptor { mojom_name, secure_only })
        };
        let disabled =
            |message: &str| -> IDLResult<Descriptor> { Err(IDLException::TypeError(message.into())) };
        match name {
            N::Geolocation => plain("geolocation", true),
            N::GeolocationApproximate => {
                disabled("Permission API support for approximate geolocation is not enabled.")
            }
            N::Notifications => plain("notifications", true),
            N::Push => {
                // Only "userVisibleOnly" push is supported for now.
                if !BooleanMember(runtime, raw, "userVisibleOnly")? {
                    return Err(IDLException::DOM(
                        "NotSupportedError",
                        "Push Permission without userVisibleOnly:true isn't supported yet.",
                    ));
                }
                plain("notifications", true)
            }
            N::Midi => plain("midi", true),
            N::Camera => plain("video_capture", true),
            N::Microphone => plain("audio_capture", true),
            N::BackgroundFetch => plain("background_fetch", true),
            N::BackgroundSync => plain("background_sync", true),
            N::PersistentStorage => plain("durable_storage", true),
            N::AmbientLightSensor => disabled("GenericSensorExtraClasses flag is not enabled."),
            N::Accelerometer | N::Gyroscope | N::Magnetometer => plain("sensors", true),
            N::ScreenWakeLock => plain("screen_wake_lock", true),
            N::Nfc => disabled("Web NFC is not enabled."),
            N::DisplayCapture => plain("display_capture", true),
            N::ClipboardRead => plain("clipboard_read", true),
            N::ClipboardWrite => plain("clipboard_write", true),
            N::PaymentHandler => plain("payment_handler", true),
            N::IdleDetection => plain("idle_detection", true),
            N::PeriodicBackgroundSync => plain("periodic_background_sync", true),
            N::SystemWakeLock => disabled("System Wake Lock is not enabled."),
            N::StorageAccess => plain("storage-access", false),
            N::WindowManagement => plain("window-management", true),
            N::LocalFonts => plain("local_fonts", true),
            N::TopLevelStorageAccess => {
                // TopLevelStorageAccessPermissionDescriptor.requestedOrigin.
                let origin = runtime.GetProperty(raw, "requestedOrigin");
                let text = runtime
                    .PrimitiveString(&origin.value)
                    .map(|units| String::from_utf16_lossy(&units))
                    .unwrap_or_default();
                if url::Url::parse(&text).is_err() {
                    return Err(IDLException::TypeError("The requested origin is invalid.".into()));
                }
                plain("top-level-storage-access", false)
            }
            N::CapturedSurfaceControl => disabled("The Captured Surface Control API is not enabled."),
            N::SpeakerSelection => disabled("The Speaker Selection API is not enabled."),
            N::KeyboardLock => plain("keyboard-lock", true),
            N::PointerLock => plain("pointer-lock", true),
            N::Fullscreen => {
                // FullscreenPermissionDescriptor: only allowWithoutGesture.
                if !BooleanMember(runtime, raw, "allowWithoutGesture")? {
                    return Err(IDLException::TypeError(
                        "Fullscreen Permission only supports allowWithoutGesture:true.".into(),
                    ));
                }
                plain("fullscreen", true)
            }
            N::WebAppInstallation => disabled("The Web App Install API is not enabled."),
            N::LocalNetworkAccess => plain("local-network-access", false),
            N::LocalNetwork => plain("local-network", false),
            N::LoopbackNetwork => plain("loopback-network", false),
        }
    }
}

// cpp: third_party/blink/renderer/modules/permissions/permissions.cc
impl<S: WindowFetchStore> PermissionsImpl for PermissionsBinding<'_, S> {
    /// Permissions::query: the parsed descriptor's state, resolved as a new
    /// PermissionStatus in the permission service's reply task.
    fn query(&mut self, permission: HostValue) -> IDLResult<HostValue> {
        let store = self.store;
        if store.IsContextDestroyed() {
            return Err(IDLException::DOM("InvalidStateError", "The document is not active"));
        }
        let descriptor = ParsePermissionDescriptor(self.Runtime()?, &permission)?;
        let state = DefaultState(&descriptor, IsSecureContext(&store.DocumentURL()));
        let runtime = self.Runtime()?;
        let resolver = NewResolver(runtime)?;
        let Some(runner) = store.FetchState().workers.TaskRunner() else {
            return Err(IDLException::DOM("InvalidStateError", "The document is not active"));
        };
        let owner = store.WeakSelf();
        let resolve = resolver.resolve.clone();
        let name = descriptor.mojom_name;
        (runner.post)(Box::new(move |runtime| {
            let Some(owner) = owner.upgrade() else {
                return;
            };
            // PermissionStatus::Take.
            let id = owner.Allocate();
            let Some(target) = owner.CreateEventTarget(id) else {
                return;
            };
            let status = Rc::new(PermissionStatus { target, name, state });
            owner.StoreAt(id, status);
            let value = owner.NativeValue(id);
            Settle(runtime, &resolve, value);
        }));
        Ok(resolver.promise)
    }
}

// cpp: third_party/blink/renderer/modules/permissions/permission_status.cc
impl<S: WindowFetchStore> PermissionStatusImpl for PermissionsBinding<'_, S> {
    fn name(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Status()?.name.into()))
    }
    fn state(&self) -> IDLResult<PermissionState> {
        Ok(self.Status()?.state)
    }
}

/// One generated Permissions / PermissionStatus member on wrapper
/// `receiver`.
pub fn Dispatch<'a, S: WindowFetchStore>(
    store: &'a S,
    runtime: Option<&'a mut dyn JavaScriptHostRuntime>,
    interface: &str,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = PermissionsBinding {
        store,
        runtime,
        receiver,
    };
    match interface {
        "Permissions" => idl::DispatchPermissions(&mut binding, operation, member, arguments),
        "PermissionStatus" => idl::DispatchPermissionStatus(&mut binding, operation, member, arguments),
        _ => None,
    }
}
