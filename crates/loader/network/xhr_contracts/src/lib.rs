//! Script-visible requests, results and transport services shared by windows.
#![allow(non_snake_case)]

use std::io;

// The script transport passes the network service's request unchanged.
pub use url_loader::HTTPRequestData as XMLHttpRequestData;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FetchResponseType {
    #[default]
    Basic,
    Cors,
    Opaque,
    OpaqueRedirect,
}

// cpp: xhr_transport/xml_http_request_transport.h:25-30
#[derive(Clone, Default)]
pub struct XMLHttpResponseData {
    pub response_type: FetchResponseType,
    pub head: bool,
    pub expected_content_length: Option<u64>,
    pub headers: Vec<(String, String)>,
    pub status: i64,
    /// The status line's reason phrase (ResourceResponse::HttpStatusText);
    /// empty when the transport reports none.
    pub status_text: String,
    pub final_url: String,
    /// The response's URL list: the request URL and each followed
    /// redirect's URL, the last being `final_url` (ResourceResponse /
    /// FetchResponseData url_list, FetchManager::Loader's url_list_). Empty
    /// when the transport reports no list; `final_url` alone then.
    pub url_list: Vec<String>,
    pub mime_type: String,
    pub body: Vec<u8>,
}

impl XMLHttpResponseData {
    /// FetchManager::Loader::DidReceiveResponse (fetch_manager.cc:739-785)
    /// allocates a stream even for an empty HTTP response. The basic and CORS
    /// filters retain it, the opaque filters discard it (fetch_response_data.cc:
    /// 62-139). This is distinct from constructing a Response with a null body.
    pub fn HasNullBody(&self) -> bool {
        self.status == 0
            || matches!(
                self.response_type,
                FetchResponseType::Opaque | FetchResponseType::OpaqueRedirect
            )
    }

    pub fn TakeFetchBody(&mut self) -> Option<Vec<u8>> {
        if self.HasNullBody() {
            None
        } else if self.head || matches!(self.status, 101 | 204 | 205 | 304) {
            Some(Vec::new())
        } else {
            Some(std::mem::take(&mut self.body))
        }
    }
}

// cpp: xhr_transport/xml_http_request_transport.h:35-46
pub trait XMLHttpRequestOperation {
    /// Explicit abort must cancel even a keepalive load. Dropping the
    /// operation during document teardown only detaches its receiver.
    fn Cancel(&mut self) {}
    fn Poll(&mut self) -> io::Result<Option<XMLHttpResponseData>>;
    /// The URLLoaderClient receiver's task runner: the transport calls
    /// `callback`, on whatever thread its work completes on, each time the
    /// operation may have something new for `Poll` (response headers, the
    /// completed response or an error), and once right away when it already
    /// has. Blink binds MojoURLLoaderClient to the frame's loading task runner
    /// (resource_request_sender.cc:294-307), so a completion arrives as a
    /// posted kNetworking task (ResourceRequestSender::OnRequestComplete,
    /// :591), never by polling. An operation that can return `Ok(None)` from
    /// `Poll` must call it; the default suits operations that are complete
    /// from their first `Poll`.
    fn SetWakeCallback(&mut self, _callback: url_loader::URLWakeCallback) {}
}
pub trait XMLHttpRequestTransport {
    fn Start(
        &mut self,
        request: &XMLHttpRequestData,
    ) -> io::Result<Box<dyn XMLHttpRequestOperation>>;
    /// The network context this transport's URLLoaderFactory belongs to also
    /// hands each frame its RestrictedCookieManager
    /// (NetworkContext::GetRestrictedCookieManager, bound by
    /// Document::SetCookieManager for core/loader/cookie_jar.cc). `None`: a
    /// context without a cookie store, whose documents see cookies disabled.
    fn RestrictedCookieManager(&self) -> Option<cookies::RestrictedCookieManager> {
        None
    }
    /// A load whose body is delivered as it arrives (EventSource's
    /// ThreadableLoader with kDoNotBufferData). Unsupported by a transport
    /// that only completes whole responses.
    fn StartStream(
        &mut self,
        _request: &XMLHttpRequestData,
    ) -> io::Result<Box<dyn XMLHttpStreamOperation>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "streamed loads are not supported",
        ))
    }
    /// NetworkContext::CreateWebSocket through the network context of this
    /// transport's URLLoaderFactory (its cookie store and user agent).
    fn StartWebSocket(
        &mut self,
        _request: websocket::WebSocketRequest,
    ) -> io::Result<websocket::WebSocketChannel> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "WebSockets are not supported",
        ))
    }
}

/// One event of a streamed response (ThreadableLoaderClient's
/// DidReceiveResponse / DidReceiveData / DidFinishLoading for a client that
/// does not buffer, kDoNotBufferData): EventSource reads its body as it
/// arrives.
#[derive(Debug)]
pub enum XMLHttpStreamEvent {
    /// The response head: status, final URL, the raw Content-Type and the
    /// header fields.
    Response {
        status: i64,
        final_url: String,
        content_type: String,
        /// The response's header fields (a media load reads Content-Range,
        /// Accept-Ranges and Content-Length).
        headers: Vec<(String, String)>,
    },
    Data(Vec<u8>),
    Finished,
}

/// A streamed load (a URLLoader whose body is a data pipe).
pub trait XMLHttpStreamOperation {
    /// The next event, if any; never waits. Data events carry at most
    /// `max_bytes` bytes.
    fn Poll(&mut self, max_bytes: usize) -> io::Result<Option<XMLHttpStreamEvent>>;
    /// The client receiver's task runner (as
    /// [`XMLHttpRequestOperation::SetWakeCallback`]).
    fn SetWakeCallback(&mut self, callback: url_loader::URLWakeCallback);
}

/// One Page's transport service shared by each of its windows: every
/// XMLHttpRequest of the Page starts through the same transport, as a
/// renderer's XHRs share its URLLoaderFactory.
pub struct SharedXMLHttpRequestTransport(
    pub std::rc::Rc<std::cell::RefCell<Box<dyn XMLHttpRequestTransport>>>,
);

impl XMLHttpRequestTransport for SharedXMLHttpRequestTransport {
    fn Start(
        &mut self,
        request: &XMLHttpRequestData,
    ) -> io::Result<Box<dyn XMLHttpRequestOperation>> {
        self.0.borrow_mut().Start(request)
    }
    fn StartStream(
        &mut self,
        request: &XMLHttpRequestData,
    ) -> io::Result<Box<dyn XMLHttpStreamOperation>> {
        self.0.borrow_mut().StartStream(request)
    }
    fn StartWebSocket(
        &mut self,
        request: websocket::WebSocketRequest,
    ) -> io::Result<websocket::WebSocketChannel> {
        self.0.borrow_mut().StartWebSocket(request)
    }
    fn RestrictedCookieManager(&self) -> Option<cookies::RestrictedCookieManager> {
        self.0.borrow().RestrictedCookieManager()
    }
}
