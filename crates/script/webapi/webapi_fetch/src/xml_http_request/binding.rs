//! XMLHttpRequest behind its generated `XMLHttpRequestImpl`
//! (idl/xml_http_request.idl, xml_http_request_event_target.idl,
//! xml_http_request_upload.idl).
//!
//! Chromium core/xmlhttprequest/xml_http_request.cc at 6c1d401f: the
//! request state machine (open / send / abort, ChangeState and its
//! readystatechange, progress and load events, the request headers, the
//! response accessors) on the native object; the load itself goes through
//! the Window's ThreadableLoader door (`doors::XMLHttpRequestLoaderHost`)
//! and events through `doors::XMLHttpRequestEventDispatcher`, which runs
//! listeners synchronously while no state is borrowed.
//!
//! Not translated (no Rechrom owner yet): the response document
//! (responseXML, responseType "document" answers null), Blob / FormData /
//! URLSearchParams / BufferSource / Document request bodies (the generated
//! wrapper converts every body by its USVString branch), CORS response
//! filtering (the transport carries no response type), the status text
//! (the transport carries none), upload progress (DidSendData), the
//! response charset (the text is decoded as UTF-8) and the
//! XMLHttpRequestProgressEventThrottle (events are not throttled).

use crate::doors::{XMLHttpRequestEventDispatcher, XMLHttpRequestLoaderHost, XMLHttpRequestProgress};
use crate::idl::{XMLHttpRequestImpl, XMLHttpRequestResponseType};
use crate::wrapper_store::FetchBindingsHost;
use interaction::script::ScriptNativeObject;
use interaction::events::EventTarget;
use javascript::javascript_runtime::{HostObjectRef, HostValue};
use std::{
    any::Any,
    cell::RefCell,
    rc::{Rc, Weak},
};
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};
use loader::fetch::xhr_transport::{XMLHttpRequestData, XMLHttpResponseData};

// XMLHttpRequest::State (xml_http_request.h).
const UNSENT: u16 = 0;
const OPENED: u16 = 1;
const HEADERS_RECEIVED: u16 = 2;
const LOADING: u16 = 3;
const DONE: u16 = 4;

/// The request and response state of one XMLHttpRequest
/// (xml_http_request.h members).
struct RequestState {
    state: u16,
    method: String,
    url: Option<url::Url>,
    async_: bool,
    send_flag: bool,
    error: bool,
    upload_complete: bool,
    timeout_ms: u32,
    with_credentials: bool,
    response_type: XMLHttpRequestResponseType,
    mime_type_override: Option<String>,
    request_headers: Vec<(String, String)>,
    /// ResourceResponse.
    response: Option<XMLHttpResponseData>,
    response_text: String,
    received_length: u64,
    /// exception_code_: the DOMException a synchronous send() throws.
    exception: Option<&'static str>,
    /// The in-flight ThreadableLoader.
    loader: Option<u64>,
}

impl Default for RequestState {
    fn default() -> Self {
        Self {
            state: UNSENT,
            method: String::new(),
            url: None,
            async_: true,
            send_flag: false,
            error: false,
            upload_complete: false,
            timeout_ms: 0,
            with_credentials: false,
            response_type: XMLHttpRequestResponseType::Empty,
            mime_type_override: None,
            request_headers: Vec::new(),
            response: None,
            response_text: String::new(),
            received_length: 0,
            exception: None,
            loader: None,
        }
    }
}

/// XMLHttpRequestUpload (xml_http_request_upload.cc): the upload's
/// EventTarget.
pub struct XMLHttpRequestUpload {
    target: Rc<EventTarget>,
}

impl ScriptNativeObject for XMLHttpRequestUpload {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "XMLHttpRequestUpload"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        Some(self.target.clone())
    }
}

/// One XMLHttpRequest (xml_http_request.cc). The facade keeps its wrapper
/// alive while [`Self::HasPendingActivity`] ([ActiveScriptWrappable]).
pub struct XMLHttpRequest {
    self_: Weak<Self>,
    target: Rc<EventTarget>,
    upload: RefCell<Option<Rc<XMLHttpRequestUpload>>>,
    state: RefCell<RequestState>,
}

impl ScriptNativeObject for XMLHttpRequest {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "XMLHttpRequest"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        Some(self.target.clone())
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(upload) = self.upload.borrow().clone() {
            visit(upload);
        }
    }
    /// XMLHttpRequest is ActiveScriptWrappable (xml_http_request.h). The
    /// store also roots it at each state change
    /// (`UpdateXMLHttpRequestActivity`); the host graph's poll covers any
    /// state change that path misses.
    fn IsActiveScriptWrappable(&self) -> bool {
        true
    }
    /// Asked between host calls; a request whose state is borrowed is
    /// mid-transition (dispatching its own events) and so still active.
    fn HasPendingActivity(&self) -> bool {
        match self.state.try_borrow() {
            Ok(state) => state.loader.is_some() || (state.send_flag && state.async_),
            Err(_) => true,
        }
    }
}

/// The value of XMLHttpRequest::response (xml_http_request.cc:447-475),
/// for the facade's `response` host member: the json, blob and
/// arraybuffer branches create script objects.
pub enum XMLHttpResponseValue {
    Text(DOMString),
    Null,
    /// FromJSONString of the response text; null when it does not parse.
    Json(String),
    ArrayBuffer(Vec<u8>),
    /// A Blob of the bytes with GetResponseMIMEType lower-cased.
    Blob { bytes: Vec<u8>, mime_type: String },
}

/// FetchUtils::IsForbiddenMethod (CONNECT, TRACE, TRACK).
fn IsForbiddenMethod(method: &str) -> bool {
    ["CONNECT", "TRACE", "TRACK"]
        .iter()
        .any(|forbidden| method.eq_ignore_ascii_case(forbidden))
}

/// IsValidHTTPToken (RFC 7230 token).
fn IsValidHTTPToken(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
        })
}

/// FetchUtils::NormalizeMethod: the six methods are upper-cased.
fn NormalizeMethod(method: &str) -> String {
    for known in ["DELETE", "GET", "HEAD", "OPTIONS", "POST", "PUT"] {
        if method.eq_ignore_ascii_case(known) {
            return known.into();
        }
    }
    method.into()
}

/// FetchUtils::NormalizeHeaderValue: strip leading and trailing HTTP
/// whitespace.
fn NormalizeHeaderValue(value: &str) -> &str {
    value.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r'))
}

/// IsValidHTTPHeaderValue: no NUL, CR or LF.
fn IsValidHTTPHeaderValue(value: &str) -> bool {
    !value.contains(['\0', '\r', '\n'])
}

/// cors::IsForbiddenRequestHeader (fetch spec "forbidden request-header").
fn IsForbiddenRequestHeader(name: &str, value: &str) -> bool {
    const FORBIDDEN: &[&str] = &[
        "accept-charset", "accept-encoding", "access-control-request-headers",
        "access-control-request-method", "connection", "content-length", "cookie",
        "cookie2", "date", "dnt", "expect", "host", "keep-alive", "origin", "referer",
        "set-cookie", "te", "trailer", "transfer-encoding", "upgrade", "via",
    ];
    let lower = name.to_ascii_lowercase();
    if FORBIDDEN.contains(&lower.as_str()) || lower.starts_with("proxy-") || lower.starts_with("sec-") {
        return true;
    }
    matches!(
        lower.as_str(),
        "x-http-method" | "x-http-method-override" | "x-method-override"
    ) && value
        .split(',')
        .any(|method| IsForbiddenMethod(method.trim()))
}

/// FetchUtils::IsForbiddenResponseHeaderName.
fn IsForbiddenResponseHeaderName(name: &str) -> bool {
    name.eq_ignore_ascii_case("set-cookie") || name.eq_ignore_ascii_case("set-cookie2")
}

/// The response header map (HTTPHeaderMap combines repeated fields with
/// ", ").
fn ResponseHeader(response: &XMLHttpResponseData, name: &str) -> Option<String> {
    let values: Vec<&str> = response
        .headers
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
        .collect();
    (!values.is_empty()).then(|| values.join(", "))
}

fn Illegal() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

impl XMLHttpRequest {
    /// XMLHttpRequest::Create (xml_http_request.cc:269-295) over the
    /// EventTarget the facade made for its wrapper.
    pub fn new(target: Rc<EventTarget>) -> Rc<Self> {
        Rc::new_cyclic(|self_| Self {
            self_: self_.clone(),
            target,
            upload: RefCell::new(None),
            state: RefCell::new(RequestState::default()),
        })
    }

    /// [ActiveScriptWrappable] XMLHttpRequest::HasPendingActivity
    /// (xml_http_request.cc:2003-2013): a request in flight keeps the
    /// wrapper alive.
    pub fn HasPendingActivity(&self) -> bool {
        let state = self.state.borrow();
        state.loader.is_some() || (state.send_flag && state.async_)
    }

    fn UrlString(&self) -> String {
        self.state
            .borrow()
            .url
            .as_ref()
            .map_or_else(String::new, |url| url.as_str().into())
    }

    /// DispatchProgressEvent (xml_http_request.cc:1270-1289).
    fn DispatchProgressEvent(
        &self,
        events: &dyn XMLHttpRequestEventDispatcher,
        event_type: &'static str,
        received_length: u64,
        expected_length: Option<u64>,
    ) {
        let expected = expected_length.unwrap_or(0);
        let length_computable = expected > 0 && received_length <= expected;
        events.DispatchEvent(
            &self.target,
            event_type,
            Some(XMLHttpRequestProgress {
                length_computable,
                loaded: received_length,
                total: if length_computable { expected } else { 0 },
            }),
        );
    }

    /// DispatchProgressEventFromSnapshot (xml_http_request.cc:1291-1295).
    fn DispatchProgressEventFromSnapshot(
        &self,
        events: &dyn XMLHttpRequestEventDispatcher,
        event_type: &'static str,
    ) {
        let (received, expected) = {
            let state = self.state.borrow();
            (
                state.received_length,
                state.response.as_ref().and_then(|r| r.expected_content_length),
            )
        };
        self.DispatchProgressEvent(events, event_type, received, expected);
    }

    /// ChangeState (xml_http_request.cc:565-570).
    fn ChangeState(&self, events: &dyn XMLHttpRequestEventDispatcher, new_state: u16) {
        {
            let mut state = self.state.borrow_mut();
            if state.state == new_state {
                return;
            }
            state.state = new_state;
        }
        self.DispatchReadyStateChangeEvent(events);
    }

    /// DispatchReadyStateChangeEvent (xml_http_request.cc:572-601).
    fn DispatchReadyStateChangeEvent(&self, events: &dyn XMLHttpRequestEventDispatcher) {
        let (async_, state) = {
            let state = self.state.borrow();
            (state.async_, state.state)
        };
        if async_ || state <= OPENED || state == DONE {
            events.DispatchEvent(&self.target, "readystatechange", None);
        }
        let (state, error) = {
            let state = self.state.borrow();
            (state.state, state.error)
        };
        if state == DONE && !error {
            self.DispatchProgressEventFromSnapshot(events, "load");
            self.DispatchProgressEventFromSnapshot(events, "loadend");
        }
    }

    /// InternalAbort (xml_http_request.cc:1209-1238): ClearResponse,
    /// ClearRequest and the loader's Cancel.
    fn InternalAbort(&self, loader: &dyn XMLHttpRequestLoaderHost) {
        let in_flight = {
            let mut state = self.state.borrow_mut();
            if state.error && state.loader.is_none() {
                return;
            }
            state.error = true;
            state.received_length = 0;
            state.response = None;
            state.response_text.clear();
            state.request_headers.clear();
            state.loader.take()
        };
        if let Some(id) = in_flight {
            loader.Cancel(id);
        }
    }

    /// HandleRequestError (xml_http_request.cc:1316-1349).
    fn HandleRequestError(
        &self,
        events: &dyn XMLHttpRequestEventDispatcher,
        exception: Option<&'static str>,
        event_type: &'static str,
    ) {
        {
            let mut state = self.state.borrow_mut();
            state.send_flag = false;
            if !state.async_ {
                state.state = DONE;
                state.exception = exception;
                return;
            }
        }
        self.ChangeState(events, DONE);
        let upload = {
            let mut state = self.state.borrow_mut();
            let complete = std::mem::replace(&mut state.upload_complete, true);
            if complete {
                None
            } else {
                self.upload.borrow().clone()
            }
        };
        // XMLHttpRequestUpload::HandleRequestError
        // (xml_http_request_upload.cc): the error event, then loadend.
        if let Some(upload) = upload {
            let progress = Some(XMLHttpRequestProgress {
                length_computable: false,
                loaded: 0,
                total: 0,
            });
            events.DispatchEvent(&upload.target, event_type, progress);
            events.DispatchEvent(&upload.target, "loadend", progress);
        }
        self.DispatchProgressEvent(events, event_type, 0, None);
        self.DispatchProgressEvent(events, "loadend", 0, None);
    }

    /// HandleNetworkError (xml_http_request.cc:1297-1303).
    fn HandleNetworkError(
        &self,
        events: &dyn XMLHttpRequestEventDispatcher,
        loader: &dyn XMLHttpRequestLoaderHost,
    ) {
        self.InternalAbort(loader);
        self.HandleRequestError(events, Some("NetworkError"), "error");
    }

    /// ThrowForLoadFailureIfNeeded (xml_http_request.cc:959-980).
    fn ThrowForLoadFailureIfNeeded(&self, reason: Option<&str>) -> IDLResult<()> {
        let exception = {
            let mut state = self.state.borrow_mut();
            if state.error && state.exception.is_none() {
                state.exception = Some("NetworkError");
            }
            state.exception
        };
        let Some(name) = exception else {
            return Ok(());
        };
        let url = self.UrlString();
        let message = match reason {
            None => format!("Failed to load '{url}'."),
            Some(reason) => format!("Failed to load '{url}': {reason}"),
        };
        Err(IDLException::DOM(name, message))
    }

    /// The response of loader `id` arrived (ThreadableLoaderClient
    /// DidReceiveResponse + DidReceiveData + DidFinishLoading,
    /// xml_http_request.cc:1680-1726, 1761-1781, 1802-1809, 1874-1929): the
    /// transport delivers the whole body at once. Run by the Window's
    /// networking task with the completion `XMLHttpRequestLoader::
    /// TakeCompletedNative` took (or by a synchronous send()).
    pub fn DidFinishLoading(
        &self,
        events: &dyn XMLHttpRequestEventDispatcher,
        response: XMLHttpResponseData,
    ) {
        {
            let mut state = self.state.borrow_mut();
            if state.error {
                return;
            }
            state.loader = None;
            state.response = Some(response);
        }
        // DidReceiveData.
        let body_length = {
            let state = self.state.borrow();
            state.response.as_ref().map_or(0, |response| response.body.len())
        };
        if self.state.borrow().state < HEADERS_RECEIVED {
            self.ChangeState(events, HEADERS_RECEIVED);
        }
        if self.state.borrow().error {
            return;
        }
        if body_length > 0 {
            {
                let mut state = self.state.borrow_mut();
                let text_response = matches!(
                    state.response_type,
                    XMLHttpRequestResponseType::Empty
                        | XMLHttpRequestResponseType::Text
                        | XMLHttpRequestResponseType::Json
                        | XMLHttpRequestResponseType::Document
                );
                if text_response {
                    let text = state
                        .response
                        .as_ref()
                        .map(|response| String::from_utf8_lossy(&response.body).into_owned())
                        .unwrap_or_default();
                    state.response_text.push_str(&text);
                }
                // TrackProgress.
                state.received_length += body_length as u64;
            }
            self.ChangeState(events, LOADING);
            if self.state.borrow().async_ {
                self.DispatchProgressEventFromSnapshot(events, "progress");
            }
            if self.state.borrow().error {
                return;
            }
        }
        // DidFinishLoading -> EndLoading.
        self.state.borrow_mut().send_flag = false;
        self.ChangeState(events, DONE);
    }

    /// ThreadableLoaderClient::DidFail (xml_http_request.cc:1648-1672) for
    /// a transport error.
    pub fn DidFail(
        &self,
        events: &dyn XMLHttpRequestEventDispatcher,
        loader: &dyn XMLHttpRequestLoaderHost,
    ) {
        if self.state.borrow().error {
            return;
        }
        self.state.borrow_mut().loader = None;
        self.HandleNetworkError(events, loader);
    }

    /// HandleDidTimeout (xml_http_request.cc:1986-1993).
    pub fn DidTimeout(
        &self,
        events: &dyn XMLHttpRequestEventDispatcher,
        loader: &dyn XMLHttpRequestLoaderHost,
    ) {
        if self.state.borrow().error {
            return;
        }
        self.state.borrow_mut().loader = None;
        self.InternalAbort(loader);
        self.HandleRequestError(events, Some("TimeoutError"), "timeout");
    }

    /// ContextDestroyed (xml_http_request.cc:1995-2001): Dispose.
    pub fn ContextDestroyed(&self, loader: &dyn XMLHttpRequestLoaderHost) {
        self.InternalAbort(loader);
        self.state.borrow_mut().send_flag = false;
    }

    /// XMLHttpRequest::response (xml_http_request.cc:447-475).
    pub fn ResponseValue(&self) -> XMLHttpResponseValue {
        let state = self.state.borrow();
        let text = || {
            if state.error || (state.state != LOADING && state.state != DONE) {
                DOMString::Text(String::new())
            } else {
                DOMString::Text(state.response_text.clone())
            }
        };
        match state.response_type {
            XMLHttpRequestResponseType::Empty | XMLHttpRequestResponseType::Text => {
                return XMLHttpResponseValue::Text(text())
            }
            _ => {}
        }
        if state.error || state.state != DONE {
            return XMLHttpResponseValue::Null;
        }
        let bytes = || {
            state
                .response
                .as_ref()
                .map(|response| response.body.clone())
                .unwrap_or_default()
        };
        match state.response_type {
            XMLHttpRequestResponseType::Json => {
                XMLHttpResponseValue::Json(state.response_text.clone())
            }
            // responseXML: no response document parser.
            XMLHttpRequestResponseType::Document => XMLHttpResponseValue::Null,
            XMLHttpRequestResponseType::Blob => XMLHttpResponseValue::Blob {
                bytes: bytes(),
                mime_type: self.ResponseMIMEType(&state).to_ascii_lowercase(),
            },
            XMLHttpRequestResponseType::Arraybuffer => XMLHttpResponseValue::ArrayBuffer(bytes()),
            XMLHttpRequestResponseType::Empty | XMLHttpRequestResponseType::Text => unreachable!(),
        }
    }

    /// GetResponseMIMEType (xml_http_request.cc:1536-1567): the override's
    /// type, else the response's, else text/xml.
    fn ResponseMIMEType(&self, state: &RequestState) -> String {
        let essence = |value: &str| {
            let essence = value.split(';').next().unwrap_or_default().trim();
            (!essence.is_empty() && essence.contains('/')).then(|| essence.to_owned())
        };
        if let Some(mime) = state.mime_type_override.as_deref().and_then(essence) {
            return mime;
        }
        state
            .response
            .as_ref()
            .and_then(|response| {
                ResponseHeader(response, "content-type")
                    .and_then(|value| essence(&value))
                    .or_else(|| essence(&response.mime_type))
            })
            .unwrap_or_else(|| "text/xml".into())
    }

    /// open(method, url, async) after its arguments are validated
    /// (xml_http_request.cc:649-726).
    fn Open(
        &self,
        loader: &dyn XMLHttpRequestLoaderHost,
        events: &dyn XMLHttpRequestEventDispatcher,
        method: &str,
        url: url::Url,
        async_: bool,
    ) -> IDLResult<()> {
        self.InternalAbort(loader);
        let previous_state = {
            let mut state = self.state.borrow_mut();
            let previous = state.state;
            state.state = UNSENT;
            state.error = false;
            state.upload_complete = false;
            if !async_ {
                if state.response_type != XMLHttpRequestResponseType::Empty {
                    return Err(IDLException::DOM(
                        "InvalidAccessError",
                        "Synchronous requests from a document must not set a response type.",
                    ));
                }
                if state.timeout_ms != 0 {
                    return Err(IDLException::DOM(
                        "InvalidAccessError",
                        "Synchronous requests must not set a timeout.",
                    ));
                }
            }
            state.method = NormalizeMethod(method);
            state.url = Some(url);
            state.async_ = async_;
            state.send_flag = false;
            previous
        };
        // Avoid dispatching readystatechange when open() is called several
        // times in a row.
        if previous_state != OPENED {
            self.ChangeState(events, OPENED);
        } else {
            self.state.borrow_mut().state = OPENED;
        }
        Ok(())
    }

    /// CreateRequest (xml_http_request.cc:982-1160).
    fn CreateRequest(
        &self,
        loader: &dyn XMLHttpRequestLoaderHost,
        events: &dyn XMLHttpRequestEventDispatcher,
        referrer: &str,
        body: Option<Vec<u8>>,
    ) -> IDLResult<()> {
        let (scheme, method, async_) = {
            let state = self.state.borrow();
            (
                state.url.as_ref().map_or_else(String::new, |url| url.scheme().to_owned()),
                state.method.clone(),
                state.async_,
            )
        };
        // Only GET is supported for blob URLs; FTP is not supported.
        let unsupported = if scheme == "blob" && method != "GET" {
            Some("'GET' is the only method allowed for 'blob:' URLs.")
        } else if scheme == "ftp" {
            Some("Making a request to a FTP URL is not supported.")
        } else {
            None
        };
        if let Some(reason) = unsupported {
            self.HandleNetworkError(events, loader);
            return if async_ {
                Ok(())
            } else {
                self.ThrowForLoadFailureIfNeeded(Some(reason))
            };
        }
        self.state.borrow_mut().send_flag = true;
        interaction::script::PendingActivityMayHaveChanged();
        if async_ {
            self.DispatchProgressEvent(events, "loadstart", 0, None);
            {
                let state = self.state.borrow();
                if !state.send_flag || state.loader.is_some() {
                    return Ok(());
                }
            }
            let upload = self.upload.borrow().clone();
            if let (Some(body), Some(upload)) = (body.as_ref(), upload) {
                events.DispatchEvent(
                    &upload.target,
                    "loadstart",
                    Some(XMLHttpRequestProgress {
                        length_computable: true,
                        loaded: 0,
                        total: body.len() as u64,
                    }),
                );
                let state = self.state.borrow();
                if !state.send_flag || state.loader.is_some() {
                    return Ok(());
                }
            }
        }
        let (request, timeout_ms) = {
            let mut state = self.state.borrow_mut();
            state.exception = None;
            state.error = false;
            (
                XMLHttpRequestData {
                    method: state.method.clone(),
                    url: state.url.as_ref().map_or_else(String::new, |url| url.as_str().into()),
                    referrer: referrer.into(),
                    body: body.unwrap_or_default(),
                    headers: state.request_headers.clone(),
                },
                state.timeout_ms,
            )
        };
        if async_ {
            let id = loader.Start(self.self_.clone(), request, timeout_ms);
            self.state.borrow_mut().loader = Some(id);
            interaction::script::PendingActivityMayHaveChanged();
            return Ok(());
        }
        match loader.LoadSynchronously(request) {
            Ok(response) => self.DidFinishLoading(events, response),
            Err(_) => self.HandleNetworkError(events, loader),
        }
        self.ThrowForLoadFailureIfNeeded(None)
    }
}

/// The receiver of one generated XMLHttpRequest member: wrapper
/// `receiver` of the Window's store (0 for the constructor), the Window's
/// loader and event doors, and the document URL (open()'s CompleteURL base
/// and the request's referrer).
pub struct XMLHttpRequestBinding<'a> {
    pub store: &'a dyn FetchBindingsHost,
    pub loader: &'a dyn XMLHttpRequestLoaderHost,
    pub events: &'a dyn XMLHttpRequestEventDispatcher,
    pub document_url: &'a str,
    /// The facade's cryptographic random source (multipart boundaries).
    pub random_bytes: &'a dyn Fn(&mut [u8]),
    pub receiver: u64,
}

impl XMLHttpRequestBinding<'_> {
    fn Request(&self) -> IDLResult<Rc<XMLHttpRequest>> {
        let object: Rc<dyn Any> = self.store.ScriptObject(self.receiver).ok_or_else(Illegal)?;
        object.downcast().map_err(|_| Illegal())
    }

    /// The two open() overloads (xml_http_request.cc:615-647):
    /// ValidateOpenArguments (xml_http_request.cc:204-227), then the user
    /// name and password.
    fn OpenWith(
        &mut self,
        method: DOMString,
        url: DOMString,
        async_: bool,
        username: Option<DOMString>,
        password: Option<DOMString>,
    ) -> IDLResult<()> {
        let request = self.Request()?;
        if self.store.IsContextDestroyed() {
            return Ok(());
        }
        let method = method.ToText();
        if !IsValidHTTPToken(&method) {
            return Err(IDLException::DOM(
                "SyntaxError",
                format!("'{method}' is not a valid HTTP method."),
            ));
        }
        if IsForbiddenMethod(&method) {
            return Err(IDLException::DOM(
                "SecurityError",
                format!("'{method}' HTTP method is unsupported."),
            ));
        }
        let base = url::Url::parse(self.document_url).ok();
        let Ok(mut url) = url::Url::options().base_url(base.as_ref()).parse(&url.ToText()) else {
            return Err(IDLException::DOM("SyntaxError", "Invalid URL"));
        };
        if let Some(username) = username {
            let _ = url.set_username(&username.ToText());
        }
        if let Some(password) = password {
            let _ = url.set_password(Some(&password.ToText()));
        }
        request.Open(self.loader, self.events, &method, url, async_)
    }
}

impl XMLHttpRequestImpl for XMLHttpRequestBinding<'_> {
    /// XMLHttpRequest::Create: a new request over a new EventTarget.
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        let id = self.store.Allocate();
        let target = self
            .store
            .CreateEventTarget(id)
            .ok_or(IDLException::NotImplemented)?;
        let request = XMLHttpRequest::new(target);
        self.store.StoreAt(id, request.clone());
        self.store.Trace(request);
        Ok(HostObjectRef { id })
    }
    fn readyState(&self) -> IDLResult<u16> {
        Ok(self.Request()?.state.borrow().state)
    }
    fn open(&mut self, method: DOMString, url: DOMString) -> IDLResult<()> {
        self.OpenWith(method, url, true, None, None)
    }
    fn open_1(
        &mut self,
        method: DOMString,
        url: DOMString,
        r#async: bool,
        username: Option<DOMString>,
        password: Option<DOMString>,
    ) -> IDLResult<()> {
        self.OpenWith(method, url, r#async, username, password)
    }
    /// setRequestHeader (xml_http_request.cc:1375-1427).
    fn setRequestHeader(&mut self, name: DOMString, value: DOMString) -> IDLResult<()> {
        let request = self.Request()?;
        let mut state = request.state.borrow_mut();
        if state.state != OPENED || state.send_flag {
            return Err(IDLException::DOM(
                "InvalidStateError",
                "The object's state must be OPENED.",
            ));
        }
        let name = name.ToText();
        let value = value.ToText();
        let normalized = NormalizeHeaderValue(&value);
        if !IsValidHTTPToken(&name) {
            return Err(IDLException::DOM(
                "SyntaxError",
                format!("'{name}' is not a valid HTTP header field name."),
            ));
        }
        if !IsValidHTTPHeaderValue(normalized) {
            return Err(IDLException::DOM(
                "SyntaxError",
                format!("'{normalized}' is not a valid HTTP header field value."),
            ));
        }
        // Refused unsafe headers are logged to the console and ignored.
        if IsForbiddenRequestHeader(&name, &value) {
            return Ok(());
        }
        // SetRequestHeaderInternal: a repeated field is combined.
        match state
            .request_headers
            .iter_mut()
            .find(|(key, _)| key.eq_ignore_ascii_case(&name))
        {
            Some((_, existing)) => {
                existing.push_str(", ");
                existing.push_str(normalized);
            }
            None => state.request_headers.push((name, normalized.to_owned())),
        }
        Ok(())
    }
    fn timeout(&self) -> IDLResult<u32> {
        Ok(self.Request()?.state.borrow().timeout_ms)
    }
    /// setTimeout (xml_http_request.cc:477-501).
    fn setTimeout(&mut self, value: u32) -> IDLResult<()> {
        let request = self.Request()?;
        let in_flight = {
            let mut state = request.state.borrow_mut();
            if !state.async_ {
                return Err(IDLException::DOM(
                    "InvalidAccessError",
                    "Timeouts cannot be set for synchronous requests made from a document.",
                ));
            }
            state.timeout_ms = value;
            state.loader
        };
        if let Some(id) = in_flight {
            self.loader.SetTimeout(id, value);
        }
        Ok(())
    }
    fn withCredentials(&self) -> IDLResult<bool> {
        Ok(self.Request()?.state.borrow().with_credentials)
    }
    /// setWithCredentials (xml_http_request.cc:603-613).
    fn setWithCredentials(&mut self, value: bool) -> IDLResult<()> {
        let request = self.Request()?;
        let mut state = request.state.borrow_mut();
        if state.state > OPENED || state.send_flag {
            return Err(IDLException::DOM(
                "InvalidStateError",
                "The value may only be set if the object's state is UNSENT or OPENED.",
            ));
        }
        state.with_credentials = value;
        Ok(())
    }
    /// upload (xml_http_request.cc:549-553): created on first access.
    fn upload(&self) -> IDLResult<HostObjectRef> {
        let request = self.Request()?;
        if let Some(upload) = request.upload.borrow().clone() {
            return Ok(HostObjectRef {
                id: self.store.EnsureObject(upload),
            });
        }
        let id = self.store.Allocate();
        let target = self
            .store
            .CreateEventTarget(id)
            .ok_or(IDLException::NotImplemented)?;
        let upload = Rc::new(XMLHttpRequestUpload { target });
        *request.upload.borrow_mut() = Some(upload.clone());
        self.store.StoreAt(id, upload);
        self.store.Trace(request);
        Ok(HostObjectRef { id })
    }
    /// send (xml_http_request.cc:728-857): InitSend, the body extracted
    /// from the XMLHttpRequestBodyInit (body::ExtractBody: a Blob, buffer
    /// source, FormData, URLSearchParams or USVString; the Content-Type it
    /// implies when none is set), then CreateRequest. A null body sends
    /// none.
    fn send(&mut self, body: HostValue) -> IDLResult<()> {
        let request = self.Request()?;
        if self.store.IsContextDestroyed() {
            request.HandleNetworkError(self.events, self.loader);
            return request.ThrowForLoadFailureIfNeeded(Some("Document is already detached."));
        }
        {
            let mut state = request.state.borrow_mut();
            if state.state != OPENED || state.send_flag {
                return Err(IDLException::DOM(
                    "InvalidStateError",
                    "The object's state must be OPENED.",
                ));
            }
            state.error = false;
        }
        let extracted = match body {
            HostValue::Undefined(_) | HostValue::Null(_) => None,
            body => Some(crate::body::ExtractBody(self.store, self.random_bytes, &body)?),
        };
        let http_body = {
            let mut state = request.state.borrow_mut();
            // AreMethodAndURLValidForSend: no body for GET / HEAD, and only
            // for schemes that support the fetch API.
            let valid = state.method != "GET"
                && state.method != "HEAD"
                && state
                    .url
                    .as_ref()
                    .is_some_and(|url| matches!(url.scheme(), "http" | "https" | "data" | "blob"));
            match extracted {
                Some(extracted) if valid => {
                    // UpdateContentTypeAndCharset (xml_http_request.cc:1597-1618):
                    // the body's type when none is set.
                    let has_type = state
                        .request_headers
                        .iter()
                        .any(|(key, _)| key.eq_ignore_ascii_case("content-type"));
                    if let (false, Some(content_type)) = (has_type, extracted.content_type) {
                        state.request_headers.push(("Content-Type".into(), content_type));
                    }
                    Some(extracted.data.ReadSync()?.to_vec())
                }
                _ => None,
            }
        };
        request.CreateRequest(self.loader, self.events, self.document_url, http_body)
    }
    /// abort (xml_http_request.cc:1162-1185).
    fn abort(&mut self) -> IDLResult<()> {
        let request = self.Request()?;
        request.InternalAbort(self.loader);
        let (async_, state, send_flag) = {
            let state = request.state.borrow();
            (state.async_, state.state, state.send_flag)
        };
        if async_
            && ((state == OPENED && send_flag) || state == HEADERS_RECEIVED || state == LOADING)
        {
            request.HandleRequestError(self.events, None, "abort");
        }
        let mut state = request.state.borrow_mut();
        if state.state == DONE {
            state.state = UNSENT;
        }
        Ok(())
    }
    /// responseURL (xml_http_request.cc:542-547): without its fragment.
    fn responseURL(&self) -> IDLResult<DOMString> {
        let request = self.Request()?;
        let state = request.state.borrow();
        let url = state
            .response
            .as_ref()
            .map(|response| match response.final_url.split_once('#') {
                Some((url, _)) => url.to_owned(),
                None => response.final_url.clone(),
            })
            .unwrap_or_default();
        Ok(DOMString::Text(url))
    }
    /// status (xml_http_request.cc:1628-1636).
    fn status(&self) -> IDLResult<u16> {
        let request = self.Request()?;
        let state = request.state.borrow();
        if state.state == UNSENT || state.state == OPENED || state.error {
            return Ok(0);
        }
        Ok(state
            .response
            .as_ref()
            .map_or(0, |response| u16::try_from(response.status).unwrap_or(0)))
    }
    /// statusText (xml_http_request.cc:1638-1646): the response's
    /// HttpStatusText once it arrived (empty when the transport reports
    /// none).
    fn statusText(&self) -> IDLResult<DOMString> {
        let request = self.Request()?;
        let state = request.state.borrow();
        if state.state == UNSENT || state.state == OPENED || state.error {
            return Ok(DOMString::Text(String::new()));
        }
        Ok(DOMString::Text(
            state
                .response
                .as_ref()
                .map_or_else(String::new, |response| response.status_text.clone()),
        ))
    }
    /// getResponseHeader (xml_http_request.cc:1509-1534).
    fn getResponseHeader(&mut self, name: DOMString) -> IDLResult<Option<DOMString>> {
        let request = self.Request()?;
        let state = request.state.borrow();
        if state.state < HEADERS_RECEIVED || state.error {
            return Ok(None);
        }
        let name = name.ToText();
        if IsForbiddenResponseHeaderName(&name) {
            return Ok(None);
        }
        Ok(state
            .response
            .as_ref()
            .and_then(|response| ResponseHeader(response, &name))
            .map(DOMString::Text))
    }
    /// getAllResponseHeaders (xml_http_request.cc:1456-1507): lower-cased
    /// names sorted by their upper-cased form, "name: value\r\n".
    fn getAllResponseHeaders(&mut self) -> IDLResult<DOMString> {
        let request = self.Request()?;
        let state = request.state.borrow();
        if state.state < HEADERS_RECEIVED || state.error {
            return Ok(DOMString::Text(String::new()));
        }
        let Some(response) = state.response.as_ref() else {
            return Ok(DOMString::Text(String::new()));
        };
        let mut names: Vec<String> = Vec::new();
        for (key, _) in &response.headers {
            if IsForbiddenResponseHeaderName(key)
                || names.iter().any(|name| name.eq_ignore_ascii_case(key))
            {
                continue;
            }
            names.push(key.clone());
        }
        let mut headers: Vec<(String, String)> = names
            .into_iter()
            .map(|name| {
                let value = ResponseHeader(response, &name).unwrap_or_default();
                (name.to_ascii_uppercase(), value)
            })
            .collect();
        headers.sort_by(|a, b| a.0.cmp(&b.0));
        let mut text = String::new();
        for (name, value) in headers {
            text.push_str(&name.to_ascii_lowercase());
            text.push_str(": ");
            text.push_str(&value);
            text.push_str("\r\n");
        }
        Ok(DOMString::Text(text))
    }
    /// overrideMimeType (xml_http_request.cc:1351-1373).
    fn overrideMimeType(&mut self, mime: DOMString) -> IDLResult<()> {
        let request = self.Request()?;
        let mut state = request.state.borrow_mut();
        if state.state == LOADING || state.state == DONE {
            return Err(IDLException::DOM(
                "InvalidStateError",
                "MimeType cannot be overridden when the state is LOADING or DONE.",
            ));
        }
        let mime = mime.ToText();
        let essence = mime.split(';').next().unwrap_or_default().trim();
        let valid = essence
            .split_once('/')
            .is_some_and(|(kind, subtype)| IsValidHTTPToken(kind) && IsValidHTTPToken(subtype));
        state.mime_type_override = Some(if valid {
            mime
        } else {
            "application/octet-stream".into()
        });
        Ok(())
    }
    fn responseType(&self) -> IDLResult<XMLHttpRequestResponseType> {
        Ok(self.Request()?.state.borrow().response_type)
    }
    /// setResponseType (xml_http_request.cc:503-536), in a Window.
    fn setResponseType(&mut self, value: XMLHttpRequestResponseType) -> IDLResult<()> {
        let request = self.Request()?;
        let mut state = request.state.borrow_mut();
        if state.state >= LOADING {
            return Err(IDLException::DOM(
                "InvalidStateError",
                "The response type cannot be set if the object's state is LOADING or DONE.",
            ));
        }
        if !state.async_ {
            return Err(IDLException::DOM(
                "InvalidAccessError",
                "The response type cannot be changed for synchronous requests made from a document.",
            ));
        }
        state.response_type = value;
        Ok(())
    }
    /// responseText (xml_http_request.cc:301-314).
    fn responseText(&self) -> IDLResult<DOMString> {
        let request = self.Request()?;
        let state = request.state.borrow();
        if !matches!(
            state.response_type,
            XMLHttpRequestResponseType::Empty | XMLHttpRequestResponseType::Text
        ) {
            return Err(IDLException::DOM(
                "InvalidStateError",
                format!(
                    "The value is only accessible if the object's 'responseType' is '' or 'text' (was '{}').",
                    state.response_type.AsStr()
                ),
            ));
        }
        if state.error || (state.state != LOADING && state.state != DONE) {
            return Ok(DOMString::Text(String::new()));
        }
        Ok(DOMString::Text(state.response_text.clone()))
    }
}
