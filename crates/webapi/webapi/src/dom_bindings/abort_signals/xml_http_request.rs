//! The Window's XMLHttpRequest wiring (Blink core/xmlhttprequest over the
//! Window's ThreadableLoader): the generated members
//! (`webapi_fetch::bindings::DispatchXMLHttpRequest`), the `response` host
//! member, the networking task's completions and the [ActiveScriptWrappable]
//! root of a request in flight. The request state machine is
//! `webapi_fetch::xml_http_request::XMLHttpRequest`; its loads go through
//! the Window's `XMLHttpRequestLoader` (the `doors::XMLHttpRequestLoaderHost`
//! door) and its events through this Window's listener invocation
//! (`doors::XMLHttpRequestEventDispatcher`).
use super::*;
use interaction::dispatch::core::dom::events::event::{Event, EventTargetRef};
use webapi_bindings::idl::{IDLOperation, IntoIDLValue};
use webapi_fetch::doors::{XMLHttpRequestEventDispatcher, XMLHttpRequestProgress};
use webapi_fetch::xml_http_request::{
    LoaderClient, NativeCompletion, NativeResult, XMLHttpRequest, XMLHttpRequestLoader,
    XMLHttpResponseValue,
};

pub use crate::window_bindings::XMLHttpRequestCompletion;

// [ActiveScriptWrappable] root reason of a request in flight.
const PENDING_ACTIVITY_ROOT: u64 = 13;

/// The script value the bootstrap lends for XMLHttpRequest (`__domWrap`):
/// the resource timing entry.
#[derive(Default)]
pub(in crate::dom_bindings) struct XMLHttpRequestScript {
    resource_timing: RefCell<Option<JavaScriptFunction>>,
}

impl XMLHttpRequestEventDispatcher for AbortInvocation<'_, '_> {
    /// EventTarget::DispatchEvent of a trusted XMLHttpRequest event at
    /// `target`, with this invocation's listener invoker.
    fn DispatchEvent(
        &self,
        target: &Rc<EventTarget>,
        event_type: &'static str,
        progress: Option<XMLHttpRequestProgress>,
    ) {
        let Some(clock) = self.owner.clock.as_ref() else {
            return;
        };
        if target.GetExecutionContext().is_none() {
            return;
        }
        // XMLHttpRequest's progress events are trusted ProgressEvents
        // (xml_http_request.cc DispatchProgressEvent); readystatechange is a
        // plain Event.
        let event = match progress {
            Some(progress) => {
                webapi_events::script_event_binding::CreateProgressEvent(
                    clock.as_ref(),
                    event_type,
                    progress.length_computable,
                    progress.loaded as f64,
                    progress.total as f64,
                )
            }
            None => {
                let event = EventRef::new(Event::CreateWithType(event_type, clock.as_ref()));
                event.borrow_mut().BaseEventMut().SetTrusted(true);
                event
            }
        };
        let current: EventTargetRef = target.clone();
        target.DispatchEventInternalWithTarget(&event, current, Some(self));
    }
}

impl AbortBindings {
    /// The Window's request loader (WindowJavaScriptBindings' `xhr`), bound
    /// once by the engine.
    pub(in crate::dom_bindings) fn BindXMLHttpRequestLoader(
        &self,
        loader: Rc<RefCell<XMLHttpRequestLoader>>,
    ) {
        assert!(
            self.xhr_loader.set(loader).is_ok(),
            "one XMLHttpRequest loader per Window"
        );
    }
    pub(in crate::dom_bindings) fn BindXMLHttpRequestScript(
        &self,
        name: &str,
        callback: &JavaScriptFunction,
    ) {
        let slot = match name {
            "__xmlHttpRequestResourceTiming" => &self.xhr_script.resource_timing,
            _ => return,
        };
        *slot.borrow_mut() = Some(callback.clone());
    }
    /// The networking task's completion handler over this Window store.
    pub(in crate::dom_bindings) fn XMLHttpRequestCompletion(&self) -> XMLHttpRequestCompletion {
        let owner = self.self_.clone();
        Rc::new(move |completion, start, end, runtime| {
            if let Some(owner) = owner.upgrade() {
                owner.CompleteXMLHttpRequest(completion, start, end, runtime);
            }
        })
    }

    /// One generated XMLHttpRequest / XMLHttpRequestUpload member on
    /// wrapper `receiver` (0 for the constructor); listeners run inside
    /// open(), send() and abort().
    pub(super) fn DispatchXMLHttpRequestGenerated(
        &self,
        interface: &str,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Option<HostResult> {
        let loader = self.xhr_loader.get()?.clone();
        if self.destroyed.get() || self.clock.is_none() {
            return Some(HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "native XMLHttpRequest execution context is unavailable",
            ));
        }
        let document_url = self
            .document
            .borrow()
            .upgrade()
            .map(|document| document.borrow().GetDocument().DocumentURL().to_owned())
            .unwrap_or_default();
        let invoker = AbortInvocation {
            owner: self,
            runtime: RefCell::new(runtime),
            native_events: RefCell::new(Vec::new()),
            synthetic: None,
        };
        let result = if interface == "XMLHttpRequest"
            && operation == IDLOperation::Get
            && member == "response"
        {
            self.XMLHttpRequestResponse(receiver, &invoker)
        } else {
            webapi_fetch::bindings::DispatchXMLHttpRequest(
                self,
                &*loader,
                &invoker,
                &document_url,
                &body::RandomBytes,
                interface,
                receiver,
                operation,
                member,
                args,
            )
        };
        drop(invoker);
        if let Some(request) = self.XMLHttpRequestOf(receiver) {
            self.UpdateXMLHttpRequestActivity(&request);
        }
        result
    }

    fn XMLHttpRequestOf(&self, receiver: u64) -> Option<Rc<XMLHttpRequest>> {
        self.NativeObject(receiver)?.downcast().ok()
    }

    /// XMLHttpRequest::response (xml_http_request.cc:447-475): text and
    /// null cross as values, the ArrayBuffer as bytes; ResponseJSON parses
    /// with the realm's intrinsic JSON and ResponseBlob is a native Blob.
    fn XMLHttpRequestResponse(&self, receiver: u64, invoker: &AbortInvocation) -> Option<HostResult> {
        use webapi_fetch::promise::ScriptJSON;
        let request = self.XMLHttpRequestOf(receiver)?;
        Some(match request.ResponseValue() {
            XMLHttpResponseValue::Text(text) => HostResult {
                value: text.IntoIDLValue(),
                ..Default::default()
            },
            XMLHttpResponseValue::Null => HostResult {
                value: HostValue::Null(JavaScriptNull),
                ..Default::default()
            },
            XMLHttpResponseValue::ArrayBuffer(bytes) => HostResult {
                value: HostValue::Bytes(bytes.into()),
                ..Default::default()
            },
            // ResponseJSON (xml_http_request.cc:405-424): v8::JSON::Parse of
            // the text; null when it does not parse.
            XMLHttpResponseValue::Json(text) => {
                let parsed = self
                    .ScriptJSON()
                    .ParseJSON(&mut **invoker.runtime.borrow_mut(), &text);
                if parsed.thrown.is_some() || parsed.exception.is_some() {
                    HostResult {
                        value: HostValue::Null(JavaScriptNull),
                        ..Default::default()
                    }
                } else {
                    parsed
                }
            }
            // ResponseBlob (xml_http_request.cc:477-505): a Blob of the
            // response bytes with the final MIME type.
            XMLHttpResponseValue::Blob { bytes, mime_type } => {
                let blob = webapi_fetch::blob::Blob::FromBytes(bytes.into(), mime_type);
                let id = self.EnsureObject(blob);
                HostResult {
                    value: self.NativeValue(id),
                    ..Default::default()
                }
            }
        })
    }

    /// The Window networking task delivers one loader completion to its
    /// request (ThreadableLoaderClient::DidFinishLoading / DidFail, the
    /// timeout timer's HandleDidTimeout), after the resource timing entry.
    fn CompleteXMLHttpRequest(
        &self,
        completion: NativeCompletion,
        start: f64,
        end: f64,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) {
        let request = match &completion.client {
            LoaderClient::XMLHttpRequest(client) => client.upgrade(),
            LoaderClient::Fetch => {
                return self.CompleteFetch(completion.id, completion.result, runtime);
            }
        };
        let Some(request) = request else {
            return;
        };
        let Some(loader) = self.xhr_loader.get().cloned() else {
            return;
        };
        if self.destroyed.get() || self.clock.is_none() {
            return;
        }
        let invoker = AbortInvocation {
            owner: self,
            runtime: RefCell::new(runtime),
            native_events: RefCell::new(Vec::new()),
            synthetic: None,
        };
        match completion.result {
            NativeResult::Finished(response) => {
                let timing = self.xhr_script.resource_timing.borrow().clone();
                if let Some(timing) = timing {
                    let result = invoker.runtime.borrow_mut().CallValue(
                        &HostValue::JavaScriptFunction(timing),
                        &HostValue::default(),
                        &[
                            HostValue::String(response.final_url.clone()),
                            HostValue::Number(start),
                            HostValue::Number(end - start),
                        ],
                    );
                    if let Some(thrown) = result.thrown {
                        invoker.runtime.borrow_mut().ReportException(&thrown);
                    }
                }
                request.DidFinishLoading(&invoker, response);
            }
            NativeResult::Failed(_) => request.DidFail(&invoker, &*loader),
            NativeResult::TimedOut => request.DidTimeout(&invoker, &*loader),
        }
        drop(invoker);
        self.UpdateXMLHttpRequestActivity(&request);
    }

    /// [ActiveScriptWrappable] XMLHttpRequest::HasPendingActivity: the
    /// wrapper of a request in flight is a root.
    fn UpdateXMLHttpRequestActivity(&self, request: &Rc<XMLHttpRequest>) {
        let Some(id) = self.identities.borrow().get(&request.ScriptIdentity()).copied() else {
            return;
        };
        let pending = request.HasPendingActivity() && !self.destroyed.get();
        let changed = if pending {
            self.xhr_pending.borrow_mut().insert(id)
        } else {
            self.xhr_pending.borrow_mut().remove(&id)
        };
        if changed {
            self.Publish([C::Root {
                id,
                reason: PENDING_ACTIVITY_ROOT,
                rooted: pending,
            }]);
        }
    }

    /// ExecutionContext teardown (XMLHttpRequest::ContextDestroyed):
    /// requests in flight are disposed and their roots released.
    pub(super) fn XMLHttpRequestContextDestroyed(&self) {
        let Some(loader) = self.xhr_loader.get().cloned() else {
            return;
        };
        let requests: Vec<Rc<XMLHttpRequest>> = self
            .xhr_pending
            .borrow()
            .iter()
            .filter_map(|&id| self.XMLHttpRequestOf(id))
            .collect();
        for request in requests {
            request.ContextDestroyed(&*loader);
            self.UpdateXMLHttpRequestActivity(&request);
        }
    }
}
