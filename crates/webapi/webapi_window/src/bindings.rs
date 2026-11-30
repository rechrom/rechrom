//! The generated interfaces of this area (`idl`): their registration
//! entries, the receiver check (Blink's WrapperTypeInfo check of the
//! generated callbacks) and the selection of each Window-owned object's
//! native implementation.
//!
//! The receivers are the Window's one Location, Navigator, Screen and
//! plugin / MIME type arrays (`window_objects`), ordinary platform objects
//! of the realm global host whose prototypes are the generated interface
//! objects. The facade's Window bindings recognise a generated member call
//! on one of them (`__domAttributeGetter`, `__domAttributeSet`, an
//! operation through `__domInvoke`, the `__domHasInterface` brand check)
//! and call `Dispatch` with the Window state the members read
//! ([`WindowObjects`]).

use javascript::javascript_runtime::{HostObjectId, HostResult, HostValue};
use webapi_bindings::idl::IDLOperation;

use crate::doors::LocationNavigation;
use crate::history::{HistoryBinding, HistoryScriptValues};
use crate::location::{Location, LocationBinding};
use interaction::default::core::frame::history::History;
use interaction::dispatch::bindings::script_invocation::ScriptInvocation;
use crate::navigator::{EmptyPluginArray, NavigatorBinding, ScreenBinding};
use crate::window_objects::{LOCATION, MIME_TYPES, NAVIGATOR, PLUGINS, SCREEN};

pub use crate::idl::{BOOTSTRAP_SOURCE, INTERFACES};

/// The Window-owned objects that are receivers of generated interfaces.
pub const GENERATED_RECEIVERS: [HostObjectId; 5] = [LOCATION, NAVIGATOR, SCREEN, PLUGINS, MIME_TYPES];

/// The interface of Window-owned object `receiver` (its prototype's).
pub fn InterfaceOf(receiver: HostObjectId) -> Option<&'static str> {
    Some(match receiver {
        LOCATION => "Location",
        NAVIGATOR => "Navigator",
        SCREEN => "Screen",
        PLUGINS => "PluginArray",
        MIME_TYPES => "MimeTypeArray",
        _ => return None,
    })
}

/// Whether Window-owned object `receiver` implements `interface` (Screen
/// also implements its parent EventTarget, which the events area answers
/// for listener records; the Window's Screen has none).
pub fn Implements(interface: &str, receiver: HostObjectId) -> bool {
    InterfaceOf(receiver) == Some(interface)
}

/// The Window state the generated members read.
pub struct WindowObjects<'a> {
    pub location: &'a Location,
    pub user_agent: &'a str,
    /// The injected viewport size, which is the screen's.
    pub screen_width: f64,
    pub screen_height: f64,
}

/// One generated member's answer: its result, and the navigation
/// Location::SetLocation requested (for the `LocationNavigator` door).
pub struct WindowOperation {
    pub result: HostResult,
    pub navigation: Option<LocationNavigation>,
}

/// Dispatch `member` of Window-owned object `receiver`. `None` when its
/// interface binds no such member for `operation`.
pub fn Dispatch(
    objects: &WindowObjects<'_>,
    receiver: HostObjectId,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<WindowOperation> {
    use crate::idl;
    let done = |result: Option<HostResult>| {
        result.map(|result| WindowOperation {
            result,
            navigation: None,
        })
    };
    match receiver {
        LOCATION => {
            let mut binding = LocationBinding {
                location: objects.location,
                navigation: None,
            };
            let result = idl::DispatchLocation(&mut binding, operation, member, arguments)?;
            Some(WindowOperation {
                result,
                navigation: binding.navigation,
            })
        }
        NAVIGATOR => done(idl::DispatchNavigator(
            &mut NavigatorBinding {
                user_agent: objects.user_agent,
            },
            operation,
            member,
            arguments,
        )),
        SCREEN => done(idl::DispatchScreen(
            &mut ScreenBinding {
                width: objects.screen_width,
                height: objects.screen_height,
            },
            operation,
            member,
            arguments,
        )),
        PLUGINS => done(idl::DispatchPluginArray(
            &mut EmptyPluginArray,
            operation,
            member,
            arguments,
        )),
        MIME_TYPES => done(idl::DispatchMimeTypeArray(
            &mut EmptyPluginArray,
            operation,
            member,
            arguments,
        )),
        _ => None,
    }
}

/// Dispatch `member` of the Window's History (history.idl). History is not
/// a Window-owned object id: its receiver is the History wrapper of the
/// Window's native wrapper store, which the facade resolves to the native
/// owner, and its members run in the facade's current script invocation
/// ([CallWith=ScriptState]: state deserialization, pushState
/// serialization, the navigate event). The facade traces the History after
/// the call (its per-world state cache retains script values). `None` when
/// History binds no such member for `operation`.
pub fn DispatchHistory(
    history: &History,
    invocation: &dyn ScriptInvocation,
    values: &dyn HistoryScriptValues,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = HistoryBinding {
        history,
        invocation,
        values,
    };
    crate::idl::DispatchHistory(&mut binding, operation, member, arguments)
}
