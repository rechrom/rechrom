//! Routing of the fetch area's generated interfaces (`webapi_fetch::
//! bindings`: AbortController, AbortSignal and Trusted Types) on the
//! Window's native wrapper store (`AbortBindings`).
//!
//! A generated getter (`__domAttributeGetter`), setter
//! (`__domAttributeSet`), operation, constructor (`__idlConstruct`) or
//! static operation (`__idlStatic`) of one of those interfaces is prepared
//! here as a continuation: AbortSignal's algorithms dispatch `abort` events
//! and Trusted Types policies call author callbacks, so the native runs
//! with the current script invocation once the bindings borrow is
//! released.
use super::*;
use webapi_fetch::bindings as fetch;

impl DOMJavaScriptBindings {
    /// The generated History members (`webapi_window` history.idl) on the
    /// Window's History wrapper: getter (`__domAttributeGetter`), setter
    /// (`__domAttributeSet`) and operations, prepared as a continuation in
    /// the current script invocation (state deserialization, pushState
    /// serialization and the navigate event run script).
    pub(super) fn PrepareHistoryMember(&self, call: &HostCall<'_>) -> Option<HostContinuation> {
        use webapi_bindings::idl::IDLOperation;
        if call.receiver != 0 || call.operation != HostOperation::kCall {
            return None;
        }
        let store = &*self.window_native_bindings;
        let history = |value: &HostValue| -> Option<HostObjectId> {
            let id = self.LocalHostObject(value)?;
            store.HistoryOf(id).map(|_| id)
        };
        let (receiver, operation, member, arguments): (HostObjectId, IDLOperation, &str, &[HostValue]) =
            match (call.member, call.arguments) {
                ("__domAttributeGetter", [value, HostValue::String(interface), HostValue::String(member), ..])
                    if interface == "History" =>
                {
                    (history(value)?, IDLOperation::Get, member, &[])
                }
                ("__domInvoke", [value, HostValue::String(kind), HostValue::String(interface), HostValue::String(member), argument, ..])
                    if kind == "__domAttributeSet" && interface == "History" =>
                {
                    (history(value)?, IDLOperation::Set, member, std::slice::from_ref(argument))
                }
                ("__domInvoke", [value, HostValue::String(member), rest @ ..])
                    if !member.starts_with("__")
                        && matches!(
                            member.as_str(),
                            "go" | "back" | "forward" | "pushState" | "replaceState"
                        ) =>
                {
                    (history(value)?, IDLOperation::Call, member, rest)
                }
                _ => return None,
            };
        let owner = self.window_native_bindings.clone();
        let member = member.to_owned();
        let arguments = arguments.to_vec();
        Some(Box::new(move |runtime| {
            owner.DispatchHistoryGenerated(receiver, operation, &member, &arguments, runtime)
        }))
    }

    /// The generated CloseWatcher (webapi_html close_watcher.idl): its
    /// constructor (`__idlConstruct`) and operations on a CloseWatcher
    /// wrapper of this store, prepared as a continuation (requestClose and
    /// close run the cancel / close listeners).
    pub(super) fn PrepareCloseWatcherMember(&self, call: &HostCall<'_>) -> Option<HostContinuation> {
        use webapi_bindings::idl::IDLOperation;
        use webapi_html::close_watcher::CloseWatcherBindings;
        if call.receiver != 0 || call.operation != HostOperation::kCall {
            return None;
        }
        let (receiver, operation, member, arguments): (HostObjectId, IDLOperation, &str, &[HostValue]) =
            match (call.member, call.arguments) {
                ("__domInvoke", [_, HostValue::String(kind), HostValue::String(interface), rest @ ..])
                    if kind == "__idlConstruct" && interface == "CloseWatcher" =>
                {
                    (0, IDLOperation::Construct, "constructor", rest)
                }
                ("__domInvoke", [value, HostValue::String(member), rest @ ..])
                    if matches!(member.as_str(), "requestClose" | "close" | "destroy") =>
                {
                    let id = self.LocalHostObject(value)?;
                    self.native_abort.CloseWatcher(id)?;
                    (id, IDLOperation::Call, member, rest)
                }
                _ => return None,
            };
        let owner = self.native_abort.clone();
        let member = member.to_owned();
        let arguments = arguments.to_vec();
        Some(Box::new(move |runtime| {
            owner.DispatchCloseWatcherGenerated(receiver, operation, &member, &arguments, runtime)
        }))
    }

    /// Whether wrapper `receiver` is a CloseWatcher of this store.
    pub(super) fn CloseWatcherImplements(&self, receiver: HostObjectId) -> bool {
        use webapi_html::close_watcher::CloseWatcherBindings;
        self.native_abort.CloseWatcher(receiver).is_some()
    }

    /// Whether wrapper `receiver` is the Window's History (history.idl).
    pub(super) fn HistoryImplements(&self, receiver: HostObjectId) -> bool {
        self.window_native_bindings.HistoryOf(receiver).is_some()
    }

    /// Whether wrapper `receiver` implements the fetch area's `interface`.
    pub(super) fn FetchImplements(&self, receiver: HostObjectId, interface: &str) -> bool {
        fetch::Implements(&*self.FetchStore(receiver), interface, receiver)
    }

    /// The wrapper store holding fetch-area wrapper `receiver`: this
    /// bindings' own store, or the Window's (its Navigation owners, which
    /// survive Window reuse) when only that one knows the receiver.
    fn FetchStore(&self, receiver: HostObjectId) -> Rc<abort_signals::AbortBindings> {
        use webapi_fetch::wrapper_store::NativeWrapperStore;
        if self.native_abort.ScriptObject(receiver).is_none()
            && self.window_native_bindings.ScriptObject(receiver).is_some()
        {
            self.window_native_bindings.clone()
        } else {
            self.native_abort.clone()
        }
    }

    pub(super) fn PrepareFetchMember(&self, call: &HostCall<'_>) -> Option<HostContinuation> {
        if call.receiver != 0 || call.operation != HostOperation::kCall {
            return None;
        }
        let receiver_interface =
            |value: &HostValue| -> Option<(HostObjectId, &'static str)> {
                let id = self.LocalHostObject(value)?;
                Some((id, fetch::ReceiverInterface(&*self.FetchStore(id), id)?))
            };
        let declares = |interface: &str, member: &str| {
            // An anonymous `stringifier;` is installed as toString.
            fetch::Interface(interface).is_some_and(|entry| {
                entry.Member(member).is_some()
                    || (member == "toString" && entry.stringifier)
                    || (member == "__idlIterate" && entry.iterable.is_some())
            })
        };
        let (receiver, interface, operation, member, arguments): (
            HostObjectId,
            &'static str,
            IDLOperation,
            &str,
            &[HostValue],
        ) = match (call.member, call.arguments) {
            ("__domAttributeGetter", [value, HostValue::String(interface), HostValue::String(member), ..]) => {
                let (id, actual) = receiver_interface(value)?;
                if actual != interface {
                    return None;
                }
                (id, actual, IDLOperation::Get, member, &[])
            }
            ("__domInvoke", [_, HostValue::String(kind), HostValue::String(interface), rest @ ..])
                if kind == "__idlConstruct" =>
            {
                let entry = fetch::Interface(interface)?;
                (0, entry.name, IDLOperation::Construct, "constructor", rest)
            }
            ("__domInvoke", [_, HostValue::String(kind), HostValue::String(interface), HostValue::String(member), rest @ ..])
                if kind == "__idlStatic" =>
            {
                let entry = fetch::Interface(interface)?;
                (0, entry.name, IDLOperation::Call, member, rest)
            }
            ("__domInvoke", [value, HostValue::String(kind), HostValue::String(interface), HostValue::String(member), argument, ..])
                if kind == "__domAttributeSet" =>
            {
                let (id, actual) = receiver_interface(value)?;
                if actual != interface {
                    return None;
                }
                (id, actual, IDLOperation::Set, member, std::slice::from_ref(argument))
            }
            ("__domInvoke", [value, HostValue::String(member), rest @ ..])
                if !member.starts_with("__") || member == "__idlIterate" =>
            {
                let (id, actual) = receiver_interface(value)?;
                if !declares(actual, member) {
                    return None;
                }
                (id, actual, IDLOperation::Call, member, rest)
            }
            _ => return None,
        };
        // The Navigation API's owners (and the NavigateEvent constructor's
        // Navigation) and the XMLHttpRequests (over the Window's loader)
        // belong to the Window's store.
        let owner = if receiver == 0
            && (fetch::IsNavigation(interface)
                || fetch::IsXMLHttpRequest(interface)
                || webapi_fetch::messaging::IsMessaging(interface))
        {
            self.window_native_bindings.clone()
        } else {
            self.FetchStore(receiver)
        };
        let member = member.to_owned();
        let arguments = if interface == "FormData" && operation == IDLOperation::Construct {
            match self.FormDataConstructorArguments(arguments) {
                Ok(arguments) => arguments,
                Err(message) => {
                    return Some(Box::new(move |_| {
                        HostResult::Failure(JavaScriptExceptionKind::kTypeError, message)
                    }))
                }
            }
        } else {
            arguments.to_vec()
        };
        Some(Box::new(move |runtime| {
            owner.DispatchGenerated(interface, receiver, operation, &member, &arguments, runtime)
        }))
    }

    /// The generated FormData(optional HTMLFormElement form, optional
    /// HTMLElement? submitter) argument conversion (V8FormData's
    /// constructor callback): `form` must be an HTMLFormElement when
    /// present and `submitter` an HTMLElement or null. They cross to the
    /// host constructor as node ids.
    fn FormDataConstructorArguments(
        &self,
        arguments: &[HostValue],
    ) -> Result<Vec<HostValue>, &'static str> {
        let node = |value: &HostValue, interface: &str| {
            self.LocalHostObject(value)
                .filter(|&id| self.ImplementsDOMInterface(id, interface))
                .map(|id| HostValue::Object(HostObjectRef { id }))
        };
        let form = match arguments.first() {
            None | Some(HostValue::Undefined(_)) => return Ok(Vec::new()),
            Some(value) => node(value, "HTMLFormElement").ok_or(
                "Failed to construct 'FormData': parameter 1 is not of type 'HTMLFormElement'.",
            )?,
        };
        let submitter = match arguments.get(1) {
            None | Some(HostValue::Undefined(_)) | Some(HostValue::Null(_)) => {
                HostValue::Null(JavaScriptNull)
            }
            Some(value) => node(value, "HTMLElement").ok_or(
                "Failed to construct 'FormData': parameter 2 is not of type 'HTMLElement'.",
            )?,
        };
        Ok(vec![form, submitter])
    }
}
