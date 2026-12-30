//! Handoff of the fetch area's generated calls (`webapi_fetch::
//! generated_calls`) to the Window store that owns the receiver, and the
//! brand checks of the Window store's CloseWatcher and History wrappers.
use super::*;
use webapi_fetch::bindings as fetch;

impl DOMJavaScriptBindings {
    /// Whether wrapper `receiver` is a CloseWatcher of this store.
    pub(super) fn CloseWatcherImplements(&self, receiver: HostObjectId) -> bool {
        use webapi_html::close_watcher::CloseWatcherBindings;
        self.native_store.CloseWatcher(receiver).is_some()
    }

    /// Whether wrapper `receiver` is the Window's History (history.idl).
    pub(super) fn HistoryImplements(&self, receiver: HostObjectId) -> bool {
        self.window_store.HistoryOf(receiver).is_some()
    }

    /// Whether wrapper `receiver` implements the fetch area's `interface`.
    pub(super) fn FetchImplements(&self, receiver: HostObjectId, interface: &str) -> bool {
        fetch::Implements(&*self.FetchStore(receiver), interface, receiver)
    }

    /// The wrapper store holding fetch-area wrapper `receiver`: this
    /// bindings' own store, or the Window's (its Navigation owners, which
    /// survive Window reuse) when only that one knows the receiver.
    fn FetchStore(&self, receiver: HostObjectId) -> Rc<window_store::WindowWrapperStore> {
        use webapi_fetch::wrapper_store::NativeWrapperStore;
        if self.native_store.ScriptObject(receiver).is_none() && self.window_store.ScriptObject(receiver).is_some() {
            self.window_store.clone()
        } else {
            self.native_store.clone()
        }
    }

    pub(super) fn PrepareFetchMember(&self, call: &HostCall<'_>) -> Option<HostContinuation> {
        let receiver_interface = |value: &HostValue| {
            let id = self.LocalHostObject(value)?;
            Some((id, fetch::ReceiverInterface(&*self.FetchStore(id), id)?))
        };
        let call = webapi_fetch::generated_calls::ReadFetchCall(call, &receiver_interface)?;
        if crate::modules::StreamPipes::AVAILABLE && !self.native_store.stream_pipes
            && (webapi_fetch::streams::IsStreamPipe(call.interface)
                || (call.interface == "ReadableStream" && matches!(call.member, "pipeTo" | "pipeThrough")))
        {
            return None;
        }
        if call.interface == "URLPattern" && !crate::modules::URLPattern::installed(&self.services.host.web_api) {
            return None;
        }
        let owner = if call.UsesWindowStore() { self.window_store.clone() } else { self.FetchStore(call.receiver) };
        let arguments = if call.IsFormDataConstructor() {
            let node = |value: &HostValue, interface: &str| {
                self.LocalHostObject(value).filter(|&id| self.ImplementsDOMInterface(id, interface)).map(|id| HostValue::Object(HostObjectRef { id }))
            };
            match webapi_fetch::generated_calls::FormDataConstructorArguments(call.arguments, &node) {
                Ok(arguments) => arguments,
                Err(message) => return Some(Box::new(move |_| HostResult::Failure(JavaScriptExceptionKind::kTypeError, message))),
            }
        } else {
            call.arguments.to_vec()
        };
        let (receiver, interface, operation, member) = (call.receiver, call.interface, call.operation, call.member.to_owned());
        Some(Box::new(move |runtime| owner.DispatchGenerated(interface, receiver, operation, &member, &arguments, runtime)))
    }
}
