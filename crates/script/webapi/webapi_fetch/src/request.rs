//! Request behind its generated `RequestImpl` (idl/request.idl,
//! idl/request_init.idl, the Body mixin of idl/body.idl). Chromium
//! core/fetch/request.cc:216-1210 and fetch_request_data.cc.
//!
//! Blink keeps a FetchRequestData (URL, method, header list, modes,
//! referrer, body buffer) behind the Request, a Headers object over its
//! header list and a dependent AbortSignal. Here the Request owns those
//! values directly and its Headers object owns the header list
//! (`headers::Headers`, guard "none": the request / request-no-cors guards
//! are not translated). The dependent signal is interaction's AbortSignal
//! (AbortSignal::Composite, the AbortSignal(script_state, signals)
//! constructor).
//!
//! Routed through `body_bindings::DispatchBody`; fetch() constructs one
//! and loads it (`global_fetch`).

use crate::blob::RejectPromise;
use crate::body::{Body, BodyConsumer, BodyData, ExtractBody, ScriptStateScope};
use crate::headers::Headers;
use crate::idl::{
    ReferrerPolicy, RequestCache, RequestCredentials, RequestDestination, RequestDuplex,
    RequestImpl, RequestInit, RequestMode, RequestRedirect,
};
use crate::promise::ScriptJSON;
use crate::wrapper_store::{FetchBindingsHost, NativeFromValue};
use interaction::abort::AbortSignal;
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{HostObjectRef, HostValue, JavaScriptHostRuntime};
use std::{any::Any, cell::RefCell, rc::Rc};
use url::Url;
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

/// Request (request.h) with its FetchRequestData.
pub struct Request {
    pub method: String,
    pub url: Url,
    pub headers: Rc<Headers>,
    pub destination: RequestDestination,
    /// ReferrerString: "" (no referrer), "about:client" or a URL.
    pub referrer: String,
    pub referrer_policy: ReferrerPolicy,
    pub mode: RequestMode,
    pub credentials: RequestCredentials,
    pub cache: RequestCache,
    pub redirect: RequestRedirect,
    pub integrity: String,
    pub keepalive: bool,
    pub is_history_navigation: bool,
    pub signal: Rc<AbortSignal>,
    /// MimeType(): extracted from the header list at construction.
    pub mime_type: RefCell<String>,
    pub body: Body,
}

impl ScriptNativeObject for Request {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "Request"
    }
    /// Request::Trace: its Headers object and signal.
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        visit(self.headers.clone());
        visit(self.signal.clone());
        // Body::Trace: the body's stream once Request.body created it.
        if let Some(stream) = self.body.Stream() {
            visit(stream);
        }
    }
}

/// FetchUtils::IsForbiddenMethod: CONNECT, TRACE and TRACK.
fn IsForbiddenMethod(method: &str) -> bool {
    ["CONNECT", "TRACE", "TRACK"]
        .iter()
        .any(|forbidden| method.eq_ignore_ascii_case(forbidden))
}

/// FetchUtils::NormalizeMethod: DELETE, GET, HEAD, OPTIONS, POST and PUT
/// are uppercased; any other method is kept.
fn NormalizeMethod(method: &str) -> String {
    for known in ["DELETE", "GET", "HEAD", "OPTIONS", "POST", "PUT"] {
        if method.eq_ignore_ascii_case(known) {
            return known.into();
        }
    }
    method.into()
}

/// IsValidHTTPToken (platform/network/http_parsers.cc): an RFC 7230 token.
fn IsValidHTTPToken(method: &str) -> bool {
    crate::headers::FetchHeaderList::IsValidHeaderName(method)
}

/// cors::IsCorsSafelistedMethod: GET, HEAD and POST.
fn IsCorsSafelistedMethod(method: &str) -> bool {
    matches!(method, "GET" | "HEAD" | "POST")
}

/// AreAnyMembersPresent (request.cc:203-214).
fn AreAnyMembersPresent(init: &RequestInit) -> bool {
    init.method.is_some()
        || init.headers.is_some()
        || init.body.is_some()
        || init.referrer.is_some()
        || init.referrerPolicy.is_some()
        || init.mode.is_some()
        || init.credentials.is_some()
        || init.cache.is_some()
        || init.redirect.is_some()
        || init.integrity.is_some()
        || init.keepalive.is_some()
        || init.priority.is_some()
        || init.signal.is_some()
}

/// The receiver of one generated Request member: wrapper `receiver` (0
/// for the constructor) of the Window's store, with the call's realm for
/// the Body mixin's promises.
pub struct RequestBinding<'a> {
    pub store: &'a dyn FetchBindingsHost,
    pub runtime: &'a mut dyn JavaScriptHostRuntime,
    pub json: &'a dyn ScriptJSON,
    pub exception: &'a dyn Fn(&str, &str) -> HostValue,
    /// The facade's cryptographic random source (multipart boundaries).
    pub random_bytes: &'a dyn Fn(&mut [u8]),
    /// ExecutionContext::BaseURL.
    pub base_url: &'a str,
    /// The Window's ScriptState invocation (the body stream's algorithms).
    pub script: ScriptStateScope<'a>,
    pub receiver: u64,
}

impl RequestBinding<'_> {
    fn Request(&self) -> IDLResult<Rc<Request>> {
        let object: Rc<dyn Any> = self
            .store
            .ScriptObject(self.receiver)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        object
            .downcast::<Request>()
            .map_err(|_| IDLException::TypeError("Illegal invocation".into()))
    }
    fn Consumer(&mut self) -> BodyConsumer<'_> {
        BodyConsumer {
            store: self.store,
            runtime: &mut *self.runtime,
            json: self.json,
            exception: self.exception,
            script: self.script,
        }
    }
    fn Bind(&self, request: Rc<Request>) -> HostObjectRef {
        let id = self.store.Allocate();
        self.store.StoreAt(id, request.clone());
        self.store.Trace(request);
        HostObjectRef { id }
    }
    /// A new dependent AbortSignal of `signals` bound to a new wrapper.
    fn DependentSignal(&self, signals: &[Rc<AbortSignal>]) -> Rc<AbortSignal> {
        let id = self.store.Allocate();
        let signal = AbortSignal::Composite(self.store.AbortSignalContext(id), signals);
        self.store.StoreAt(id, signal.clone());
        signal
    }

    /// Request::CreateRequestWithRequestOrString (request.cc:330-912).
    fn Create(
        &mut self,
        input_request: Option<Rc<Request>>,
        input_string: &str,
        init: RequestInit,
    ) -> IDLResult<Rc<Request>> {
        let base_url = Url::parse(self.base_url).ok();
        let type_error = |message: String| Err(IDLException::TypeError(message));
        // "Set |request| to a new request" copying the input's fields.
        let (mut url, mut method, header_list, mut destination, mut referrer, mut referrer_policy) =
            match &input_request {
                Some(input) => (
                    input.url.clone(),
                    input.method.clone(),
                    Some(input.headers.header_list.borrow()),
                    input.destination,
                    input.referrer.clone(),
                    input.referrer_policy,
                ),
                None => (
                    Url::parse("about:blank").expect("about:blank"),
                    "GET".to_owned(),
                    None,
                    RequestDestination::Empty,
                    "about:client".to_owned(),
                    ReferrerPolicy::Empty,
                ),
            };
        let headers = match header_list {
            Some(list) => Headers::CreateWithList(&list),
            None => Headers::Create(),
        };
        let (mut mode, mut credentials, mut cache, mut redirect, mut integrity, mut keepalive) =
            match &input_request {
                Some(input) => (
                    input.mode,
                    input.credentials,
                    input.cache,
                    input.redirect,
                    input.integrity.clone(),
                    input.keepalive,
                ),
                None => (
                    RequestMode::NoCors,
                    RequestCredentials::Include,
                    RequestCache::Default,
                    RequestRedirect::Follow,
                    String::new(),
                    false,
                ),
            };
        let mut is_history_navigation = input_request
            .as_ref()
            .is_some_and(|input| input.is_history_navigation);
        // "Set |signal| to input's signal."
        let mut signal = input_request.as_ref().map(|input| input.signal.clone());

        // "If |input| is a string": parse it against the API base URL.
        if input_request.is_none() {
            let Ok(parsed) = Url::options().base_url(base_url.as_ref()).parse(input_string) else {
                return type_error(format!("Failed to parse URL from {input_string}"));
            };
            if !parsed.username().is_empty() || parsed.password().is_some() {
                return type_error(format!(
                    "Request cannot be constructed from a URL that includes credentials: {input_string}"
                ));
            }
            url = parsed;
        }

        // "If any of |init|'s members are present".
        let any_members = AreAnyMembersPresent(&init);
        if any_members {
            destination = RequestDestination::Empty;
            if mode == RequestMode::Navigate {
                mode = RequestMode::SameOrigin;
            }
            is_history_navigation = false;
            referrer = "about:client".into();
            referrer_policy = ReferrerPolicy::Empty;
        }

        // init["referrer"] (request.cc:458-492).
        if let Some(value) = &init.referrer {
            let value = value.ToText();
            if value.is_empty() {
                referrer = String::new();
            } else {
                let Ok(parsed) = Url::options().base_url(base_url.as_ref()).parse(&value) else {
                    return type_error(format!("Referrer '{value}' is not a valid URL."));
                };
                let client = parsed.scheme() == "about"
                    && parsed.host_str().unwrap_or("").is_empty()
                    && parsed.path() == "client";
                let same_origin = base_url
                    .as_ref()
                    .is_some_and(|base| base.origin() == parsed.origin());
                referrer = if client || !same_origin {
                    "about:client".into()
                } else {
                    parsed.into()
                };
            }
        }
        if let Some(policy) = init.referrerPolicy {
            referrer_policy = policy;
        }
        // init["mode"] (request.cc:535-555).
        match init.mode {
            Some(RequestMode::Navigate) => {
                return type_error(
                    "Cannot construct a Request with a RequestInit whose mode member is set as 'navigate'."
                        .into(),
                )
            }
            Some(value) => mode = value,
            None if input_request.is_none() => mode = RequestMode::Cors,
            None => {}
        }
        match init.credentials {
            Some(value) => credentials = value,
            None if input_request.is_none() => credentials = RequestCredentials::SameOrigin,
            None => {}
        }
        if let Some(value) = init.cache {
            cache = value;
        }
        if cache == RequestCache::OnlyIfCached && mode != RequestMode::SameOrigin {
            return type_error("'only-if-cached' can be set only with 'same-origin' mode".into());
        }
        if let Some(value) = init.redirect {
            redirect = value;
        }
        if let Some(value) = &init.integrity {
            integrity = value.ToText();
        }
        if let Some(value) = init.keepalive {
            keepalive = value;
        }
        // init["method"] (request.cc:703-724).
        if let Some(value) = &init.method {
            let value = value.ToText();
            if !IsValidHTTPToken(&value) {
                return type_error(format!("'{value}' is not a valid HTTP method."));
            }
            if IsForbiddenMethod(&value) {
                return type_error(format!("'{value}' HTTP method is unsupported."));
            }
            method = NormalizeMethod(&value);
        }
        // init["signal"].
        if let Some(value) = &init.signal {
            signal = match value {
                Some(object) => Some(
                    self.store
                        .SignalFromValue(&HostValue::Object(*object))
                        .ok_or_else(|| IDLException::TypeError("Invalid signal".into()))?,
                ),
                None => None,
            };
        }
        // "Set |r|'s signal to a new dependent abort signal from |signals|".
        let signals: Vec<Rc<AbortSignal>> = signal.into_iter().collect();
        let request_signal = self.DependentSignal(&signals);

        // "If |r|'s request's mode is "no-cors"" (request.cc:776-788).
        if mode == RequestMode::NoCors && !IsCorsSafelistedMethod(&method) {
            return type_error(format!("'{method}' is unsupported in no-cors mode."));
        }
        // Fill the headers (request.cc:790-814).
        if any_members {
            if init.headers.is_some() {
                headers.header_list.borrow_mut().ClearList();
                headers.FillWith(init.headers.clone())?;
            }
        }

        // The body (request.cc:816-893).
        let input_body = input_request.as_ref().and_then(|input| input.body.Buffer());
        let init_body = init
            .body
            .as_ref()
            .filter(|body| !matches!(body, HostValue::Null(_) | HostValue::Undefined(_)));
        if (init_body.is_some() || input_body.is_some()) && (method == "GET" || method == "HEAD") {
            return type_error("Request with GET/HEAD method cannot have body.".into());
        }
        let mut body: Option<BodyData> = input_body.clone();
        if let Some(init_body) = init_body {
            let extracted = ExtractBody(self.store, self.random_bytes, init_body)?;
            if let Some(content_type) = extracted.content_type {
                if !headers.header_list.borrow().Has("content-type") {
                    headers.Append("Content-Type", &content_type)?;
                }
            }
            body = Some(extracted.data);
        }
        let body_from_input = init_body.is_none() && input_body.is_some();
        if body_from_input && input_request.as_ref().is_some_and(|input| input.body.IsBodyUsed()) {
            return type_error(
                "Cannot construct a Request with a Request object that has already been used."
                    .into(),
            );
        }
        let mime_type = headers.header_list.borrow().ExtractMIMEType();
        // "If |input| is a Request object and |input|'s request's body is
        // non-null": its body becomes a disturbed dummy stream.
        if let (Some(input), Some(_)) = (&input_request, &input_body) {
            input.body.Disturb();
        }
        Ok(Rc::new(Request {
            method,
            url,
            headers,
            destination,
            referrer,
            referrer_policy,
            mode,
            credentials,
            cache,
            redirect,
            integrity,
            keepalive,
            is_history_navigation,
            signal: request_signal,
            mime_type: RefCell::new(mime_type),
            body: Body::new(body),
        }))
    }
}

impl RequestImpl for RequestBinding<'_> {
    /// Request::Create (request.cc:928-1010): a Request or a USVString.
    fn Constructor(&mut self, input: HostValue, init: RequestInit) -> IDLResult<HostObjectRef> {
        let request = match &input {
            HostValue::String(text) => self.Create(None, text, init)?,
            HostValue::String16(units) => {
                self.Create(None, &String::from_utf16_lossy(units), init)?
            }
            value => {
                let input = NativeFromValue::<Request>(self.store, value).ok_or_else(|| {
                    IDLException::TypeError(
                        "Failed to construct 'Request': The provided value is not of type '(Request or USVString)'."
                            .into(),
                    )
                })?;
                self.Create(Some(input), "", init)?
            }
        };
        Ok(self.Bind(request))
    }
    fn method(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Request()?.method.clone()))
    }
    fn url(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Request()?.url.to_string()))
    }
    fn getHeaders(&self) -> IDLResult<HostObjectRef> {
        let headers = self.Request()?.headers.clone();
        Ok(HostObjectRef {
            id: self.store.EnsureObject(headers),
        })
    }
    fn destination(&self) -> IDLResult<RequestDestination> {
        Ok(self.Request()?.destination)
    }
    /// Request::referrer (request.cc:1051-1058).
    fn referrer(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Request()?.referrer.clone()))
    }
    fn getReferrerPolicy(&self) -> IDLResult<ReferrerPolicy> {
        Ok(self.Request()?.referrer_policy)
    }
    fn mode(&self) -> IDLResult<RequestMode> {
        Ok(self.Request()?.mode)
    }
    fn credentials(&self) -> IDLResult<RequestCredentials> {
        Ok(self.Request()?.credentials)
    }
    fn cache(&self) -> IDLResult<RequestCache> {
        Ok(self.Request()?.cache)
    }
    fn redirect(&self) -> IDLResult<RequestRedirect> {
        Ok(self.Request()?.redirect)
    }
    fn integrity(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Request()?.integrity.clone()))
    }
    fn keepalive(&self) -> IDLResult<bool> {
        Ok(self.Request()?.keepalive)
    }
    fn signal(&self) -> IDLResult<HostObjectRef> {
        let signal = self.Request()?.signal.clone();
        Ok(HostObjectRef {
            id: self.store.EnsureObject(signal),
        })
    }
    /// Request::duplex: "half".
    fn duplex(&self) -> IDLResult<RequestDuplex> {
        self.Request()?;
        Ok(RequestDuplex::Half)
    }
    fn isHistoryNavigation(&self) -> IDLResult<bool> {
        Ok(self.Request()?.is_history_navigation)
    }
    /// Request::clone (request.cc:1188-1210): the same data and body bytes,
    /// a copy of the header list and a signal following this one.
    fn clone(&mut self) -> IDLResult<HostObjectRef> {
        let request = self.Request()?;
        if request.body.IsBodyUsed() {
            return Err(IDLException::TypeError("Request body is already used".into()));
        }
        let signal = self.DependentSignal(std::slice::from_ref(&request.signal));
        let clone = Rc::new(Request {
            method: request.method.clone(),
            url: request.url.clone(),
            headers: Headers::CreateWithList(&request.headers.header_list.borrow()),
            destination: request.destination,
            referrer: request.referrer.clone(),
            referrer_policy: request.referrer_policy,
            mode: request.mode,
            credentials: request.credentials,
            cache: request.cache,
            redirect: request.redirect,
            integrity: request.integrity.clone(),
            keepalive: request.keepalive,
            is_history_navigation: request.is_history_navigation,
            signal,
            mime_type: RefCell::new(request.mime_type.borrow().clone()),
            body: Body::new(request.body.Buffer()),
        });
        Ok(self.Bind(clone))
    }
    fn bodyUsed(&self) -> IDLResult<bool> {
        Ok(self.Request()?.body.IsBodyUsed())
    }
    fn arrayBuffer(&mut self) -> IDLResult<HostValue> {
        match self.Request() {
            Ok(request) => self.Consumer().ArrayBuffer(&request.body),
            Err(error) => RejectPromise(self.runtime, self.exception, error),
        }
    }
    fn blob(&mut self) -> IDLResult<HostValue> {
        match self.Request() {
            Ok(request) => {
                let mime_type = request.mime_type.borrow().clone();
                self.Consumer().Blob(&request.body, &mime_type)
            }
            Err(error) => RejectPromise(self.runtime, self.exception, error),
        }
    }
    fn json(&mut self) -> IDLResult<HostValue> {
        match self.Request() {
            Ok(request) => self.Consumer().Json(&request.body),
            Err(error) => RejectPromise(self.runtime, self.exception, error),
        }
    }
    fn text(&mut self) -> IDLResult<HostValue> {
        match self.Request() {
            Ok(request) => self.Consumer().Text(&request.body),
            Err(error) => RejectPromise(self.runtime, self.exception, error),
        }
    }
}
