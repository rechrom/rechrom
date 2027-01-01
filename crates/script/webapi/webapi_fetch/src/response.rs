//! Response behind its generated `ResponseImpl` (idl/response.idl,
//! idl/response_init.idl, the Body mixin of idl/body.idl). Chromium
//! core/fetch/response.cc:105-588 and fetch_response_data.cc.
//!
//! Blink keeps a FetchResponseData (type, URL list, status, status
//! message, header list, body buffer) behind the Response and a Headers
//! object over its header list; here the Response owns those values and
//! its Headers object owns the header list with the response or immutable guard.
//!
//! Routed through `body_bindings::DispatchBody`; fetch() resolves with
//! `Response::FromNetwork` (`global_fetch`).

use crate::blob::RejectPromise;
use crate::body::{Body, BodyConsumer, BodyData, ExtractBody, ScriptStateScope};
use crate::headers::{FetchHeaderList, Guard, Headers};
use crate::idl::{ResponseImpl, ResponseInit, ResponseType};
use crate::promise::{Completed, ScriptJSON};
use crate::readable_stream_bytes_consumer::{Conversion, StartLoading};
use crate::script_value::host;
use crate::streams::{array_buffer::ArrayBuffers, ReadableStream};
use crate::wrapper_store::{FetchBindingsHost, NativeFromValue};
use interaction::script::{ScriptInvocation, ScriptNativeObject, Value};
use javascript::javascript_runtime::{HostObjectRef, HostValue, JavaScriptHostRuntime};
use std::{any::Any, cell::RefCell, rc::Rc, sync::Arc};
use url::Url;
use webapi_bindings::idl::{DOMString, IDLException, IDLResult, ScriptException};

/// The window's captured intrinsics, borrowed only when loading a
/// supplied stream. The loader cannot borrow the binding across async reads.
pub struct StreamContext {
    pub buffers: Option<ArrayBuffers>,
    pub parse: Option<Value>,
}

/// Response (response.h) with its FetchResponseData.
pub struct Response {
    pub r#type: ResponseType,
    /// The URL list; the last one is the response's URL.
    pub url_list: Vec<String>,
    pub status: u16,
    pub status_text: String,
    pub headers: Rc<Headers>,
    /// MimeType(): extracted from the header list at construction.
    pub mime_type: RefCell<String>,
    pub body: Body,
}

impl ScriptNativeObject for Response {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "Response"
    }
    /// Response::Trace: its Headers object and its body's stream.
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        visit(self.headers.clone());
        if let Some(stream) = self.body.Stream() {
            visit(stream);
        }
    }
}

impl Response {
    /// The Response of a completed network fetch (Response::Create(
    /// ExecutionContext*, FetchResponseData*) over the loader's data): a
    /// basic response with the transport's status, final URL, header list
    /// and body bytes. fetch()'s network and blob: URL responses.
    pub fn FromNetwork(
        status: u16,
        status_text: String,
        url_list: Vec<String>,
        header_list: &FetchHeaderList,
        body: Option<Arc<[u8]>>,
        response_type: ResponseType,
    ) -> Rc<Self> {
        let headers = Headers::CreateWithList(Guard::Immutable, header_list);
        let mime_type = header_list.ExtractMIMEType();
        Rc::new(Self {
            r#type: response_type,
            url_list,
            status,
            status_text,
            headers,
            mime_type: RefCell::new(mime_type),
            body: Body::new(body.map(BodyData::Bytes)),
        })
    }
}

/// IsNullBodyStatus (response.cc:105-111).
fn IsNullBodyStatus(status: u16) -> bool {
    matches!(status, 101 | 204 | 205 | 304)
}

/// IsValidReasonPhrase (response.cc:113-126): HTAB, SP / VCHAR, obs-text.
fn IsValidReasonPhrase(status_text: &str) -> bool {
    status_text
        .chars()
        .all(|c| c == '\t' || ('\u{20}'..='\u{7E}').contains(&c) || ('\u{80}'..='\u{FF}').contains(&c))
}

/// network_utils::IsRedirectResponseCode.
fn IsRedirectResponseCode(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

/// The receiver of one generated Response member: wrapper `receiver` (0
/// for the constructor and the static operations) of the Window's store,
/// with the call's realm for the Body mixin's promises.
pub struct ResponseBinding<'a> {
    pub store: &'a dyn FetchBindingsHost,
    pub runtime: &'a mut dyn JavaScriptHostRuntime,
    pub json: &'a dyn ScriptJSON,
    pub exception: &'a dyn Fn(&str, &str) -> HostValue,
    /// The facade's cryptographic random source (multipart boundaries).
    pub random_bytes: &'a dyn Fn(&mut [u8]),
    /// ExecutionContext::BaseURL (CompleteURL of Response.redirect).
    pub base_url: &'a str,
    /// The Window's ScriptState invocation (the body stream's algorithms).
    pub script: ScriptStateScope<'a>,
    pub stream_context: &'a dyn Fn() -> StreamContext,
    pub receiver: u64,
}

impl ResponseBinding<'_> {
    fn Response(&self) -> IDLResult<Rc<Response>> {
        let object: Rc<dyn Any> = self
            .store
            .ScriptObject(self.receiver)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        object
            .downcast::<Response>()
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
    /// Acquire the Window's current ScriptState for the synchronous start
    /// of a read or tee. Subsequent callbacks run in their own invocation.
    fn WithStream<T>(
        &mut self,
        run: impl FnOnce(&dyn ScriptInvocation) -> Result<T, Value>,
    ) -> IDLResult<T> {
        let mut start = Some(run);
        let mut result = None;
        (self.script)(self.runtime, &mut |i| {
            if let Some(start) = start.take() {
                result = Some(start(i));
            }
        });
        result
            .ok_or_else(|| IDLException::TypeError("The stream's realm is unavailable".into()))?
            .map_err(|e| IDLException::Script(ScriptException {
                thrown: Some(host(&e)),
                exception: None,
            }))
    }

    /// Body::LoadAndConvertBody (body.cc:230-262). The completed buffer
    /// path also handles null bodies. Streams use a reader until EOF.
    fn LoadAndConvertBody(
        &mut self,
        complete: impl FnOnce(&mut BodyConsumer<'_>, &Response) -> IDLResult<HostValue>,
        conversion: impl FnOnce(&Response, Option<Value>) -> Conversion,
    ) -> IDLResult<HostValue> {
        let response = match self.Response() {
            Ok(response) => response,
            Err(e) => return RejectPromise(self.runtime, self.exception, e),
        };
        let Some(source) = response.body.StreamSource() else {
            return complete(&mut self.Consumer(), &response);
        };
        if let Err(e) = response.body.RejectInvalidConsumption() {
            return RejectPromise(self.runtime, self.exception, e);
        }
        let StreamContext { buffers, parse } = (self.stream_context)();
        let Some(buffers) = buffers else {
            return RejectPromise(
                self.runtime,
                self.exception,
                IDLException::TypeError("The stream's realm is unavailable".into()),
            );
        };
        let promise = self.WithStream(|i| {
            StartLoading(i, source, buffers, conversion(&response, parse))
        });
        match promise {
            Ok(promise) => Ok(host(&promise.0)),
            Err(e) => RejectPromise(self.runtime, self.exception, e),
        }
    }

    fn Bind(&self, response: Rc<Response>) -> HostObjectRef {
        let id = self.store.Allocate();
        self.store.StoreAt(id, response.clone());
        self.store.Trace(response);
        HostObjectRef { id }
    }

    /// Response::Create(script_state, body, content_type, init)
    /// (response.cc:234-328).
    fn Create(
        &self,
        body: Body,
        content_type: Option<String>,
        init: ResponseInit,
    ) -> IDLResult<Rc<Response>> {
        let status = init.status;
        // "1. If |init|'s status member is not in the range 200 to 599".
        if !(200..=599).contains(&status) {
            return Err(IDLException::RangeError(format!(
                "The status provided ({status}) is outside the range [200, 599]."
            )));
        }
        // "2. If |init|'s statusText member does not match the
        // Reason-Phrase token production".
        let status_text = init.statusText.ToText();
        if !IsValidReasonPhrase(&status_text) {
            return Err(IDLException::TypeError("Invalid statusText".into()));
        }
        let headers = Headers::Guarded(Guard::Response);
        // "7. If |init|'s headers exists, then fill |r|'s headers".
        if init.headers.is_some() {
            headers.FillWith(init.headers)?;
        }
        // "8. If body is non-null".
        if body.HasBody() {
            if IsNullBodyStatus(status) {
                return Err(IDLException::TypeError(
                    "Response with null body status cannot have body".into(),
                ));
            }
            // Response::Create (core/fetch/response.cc:298-308).
            if body.IsBodyLocked() || body.IsBodyUsed() {
                return Err(IDLException::TypeError(
                    "Response body object should not be disturbed or locked".into(),
                ));
            }
            if let Some(content_type) = content_type {
                if !content_type.is_empty() && !headers.header_list.borrow().Has("Content-Type") {
                    headers.header_list.borrow_mut().Append("Content-Type", &content_type);
                }
            }
        }
        let mime_type = headers.header_list.borrow().ExtractMIMEType();
        Ok(Rc::new(Response {
            r#type: ResponseType::Default,
            url_list: Vec::new(),
            status,
            status_text,
            headers,
            mime_type: RefCell::new(mime_type),
            body,
        }))
    }
}

impl ResponseImpl for ResponseBinding<'_> {
    /// Response::Create(script_state, body, init) (response.cc:138-232):
    /// extract a non-null body, then Create.
    fn Constructor(&mut self, body: HostValue, init: ResponseInit) -> IDLResult<HostObjectRef> {
        let (data, content_type) = match &body {
            HostValue::Null(_) | HostValue::Undefined(_) => (Body::new(None), None),
            body => {
                if let Some(stream) = NativeFromValue::<ReadableStream>(self.store, body) {
                    (Body::FromStream(stream), None)
                } else {
                    let extracted = ExtractBody(self.store, self.random_bytes, body)?;
                    (Body::new(Some(extracted.data)), extracted.content_type)
                }
            }
        };
        let response = self.Create(data, content_type, init)?;
        Ok(self.Bind(response))
    }
    /// Response::error (response.cc:343-350): a network error response.
    fn error(&mut self) -> IDLResult<HostObjectRef> {
        let response = Rc::new(Response {
            r#type: ResponseType::Error,
            url_list: Vec::new(),
            status: 0,
            status_text: String::new(),
            headers: Headers::Guarded(Guard::Immutable),
            mime_type: RefCell::new(String::new()),
            body: Body::new(None),
        });
        Ok(self.Bind(response))
    }
    /// Response::redirect (response.cc:352-374).
    fn redirect(&mut self, url: DOMString, status: u16) -> IDLResult<HostObjectRef> {
        let url = url.ToText();
        let base = Url::parse(self.base_url).ok();
        let Ok(parsed) = Url::options().base_url(base.as_ref()).parse(&url) else {
            return Err(IDLException::TypeError(format!("Failed to parse URL from {url}")));
        };
        if !IsRedirectResponseCode(status) {
            return Err(IDLException::RangeError("Invalid status code".into()));
        }
        let headers = Headers::Guarded(Guard::Immutable);
        headers.header_list.borrow_mut().Set("Location", parsed.as_str());
        let response = Rc::new(Response {
            r#type: ResponseType::Default,
            url_list: Vec::new(),
            status,
            status_text: String::new(),
            headers,
            mime_type: RefCell::new(String::new()),
            body: Body::new(None),
        });
        Ok(self.Bind(response))
    }
    /// Response::staticJson (response.cc:376-408): the data serialized to
    /// JSON (v8::JSON::Stringify), as an application/json body.
    fn staticJson(&mut self, data: HostValue, init: ResponseInit) -> IDLResult<HostObjectRef> {
        let serialized = Completed(self.json.StringifyJSON(self.runtime, &data))?;
        let text = match serialized {
            HostValue::String(text) => text,
            HostValue::String16(units) => String::from_utf16_lossy(&units),
            _ => return Err(IDLException::TypeError("The data is not JSON serializable".into())),
        };
        let body = BodyData::Bytes(Arc::from(text.into_bytes()));
        let response = self.Create(Body::new(Some(body)), Some("application/json".into()), init)?;
        Ok(self.Bind(response))
    }
    fn r#type(&self) -> IDLResult<ResponseType> {
        Ok(self.Response()?.r#type)
    }
    /// Response::url (response.cc:477-489): the last URL without its
    /// fragment, or the empty string.
    fn url(&self) -> IDLResult<DOMString> {
        let response = self.Response()?;
        let url = response
            .url_list
            .last()
            .map(|url| url.split_once('#').map_or(url.as_str(), |(url, _)| url).to_owned())
            .unwrap_or_default();
        Ok(DOMString::Text(url))
    }
    /// Response::redirected (response.cc:491-493).
    fn redirected(&self) -> IDLResult<bool> {
        Ok(self.Response()?.url_list.len() > 1)
    }
    fn status(&self) -> IDLResult<u16> {
        Ok(self.Response()?.status)
    }
    /// Response::ok (response.cc:500-504).
    fn ok(&self) -> IDLResult<bool> {
        Ok((200..=299).contains(&self.Response()?.status))
    }
    fn statusText(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Response()?.status_text.clone()))
    }
    fn headers(&self) -> IDLResult<HostObjectRef> {
        let headers = self.Response()?.headers.clone();
        Ok(HostObjectRef {
            id: self.store.EnsureObject(headers),
        })
    }
    /// Response::clone (response.cc:516-530).
    fn clone(&mut self) -> IDLResult<HostObjectRef> {
        let response = self.Response()?;
        // 1. If this is unusable (its body is locked or disturbed), throw.
        if response.body.IsBodyLocked() || response.body.IsBodyUsed() {
            return Err(IDLException::TypeError("Response body is already used".into()));
        }
        // BodyStreamBuffer::Tee (body_stream_buffer.cc:288-333). Replace
        // both streams: the input was locked by the tee's own reader.
        let body = if let Some(source) = response.body.StreamSource() {
            let (left, right) = self.WithStream(|i| crate::streams::TeeForBody(i, source))?;
            response.body.SetStream(left);
            self.store.Trace(response.clone());
            Body::FromStream(right)
        } else {
            Body::new(response.body.Buffer())
        };
        let clone = Rc::new(Response {
            r#type: response.r#type,
            url_list: response.url_list.clone(),
            status: response.status,
            status_text: response.status_text.clone(),
            headers: response.headers.CloneHeaders(),
            mime_type: RefCell::new(response.mime_type.borrow().clone()),
            body,
        });
        Ok(self.Bind(clone))
    }
    fn bodyUsed(&self) -> IDLResult<bool> {
        Ok(self.Response()?.body.IsBodyUsed())
    }
    fn arrayBuffer(&mut self) -> IDLResult<HostValue> {
        self.LoadAndConvertBody(
            |consumer, r| consumer.ArrayBuffer(&r.body),
            |_, _| Conversion::ArrayBuffer,
        )
    }
    fn bytes(&mut self) -> IDLResult<HostValue> {
        self.LoadAndConvertBody(
            |consumer, r| consumer.Bytes(&r.body),
            |_, _| Conversion::Bytes,
        )
    }
    fn blob(&mut self) -> IDLResult<HostValue> {
        self.LoadAndConvertBody(
            |consumer, r| {
                let mime_type = r.mime_type.borrow().clone();
                consumer.Blob(&r.body, &mime_type)
            },
            |r, _| Conversion::Blob(r.mime_type.borrow().clone()),
        )
    }
    fn json(&mut self) -> IDLResult<HostValue> {
        self.LoadAndConvertBody(
            |consumer, r| consumer.Json(&r.body),
            |_, parse| Conversion::Json(parse),
        )
    }
    fn text(&mut self) -> IDLResult<HostValue> {
        self.LoadAndConvertBody(
            |consumer, r| consumer.Text(&r.body),
            |_, _| Conversion::Text,
        )
    }
}
