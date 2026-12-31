//! HTTP operations shared by the native client and embedder transports.
use super::HTTPTransportOptions;
use std::{io, sync::Arc, time::Instant};

// cpp: http_transport/http_request.h:12-18
#[derive(Clone, Debug, Default)]
pub struct HTTPRequestData {
    pub method: String,
    pub url: String,
    pub referrer: String,
    /// None preserves an existing caller-prepared referrer. Document resource
    /// owners always supply Some(document policy), including explicit omission.
    pub referrer_policy: Option<crate::http_transport::ReferrerPolicy>,
    pub body: Vec<u8>,
    pub headers: Vec<(String, String)>,
    pub priority: HTTPRequestPriority,
    pub fetch: Option<crate::http_transport::NetworkFetchOptions>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum HTTPRequestPriority {
    #[default]
    Normal = 0,
    High = 1,
    /// Chromium's `ResourceLoadPriority::kVeryHigh`, mapped to the network
    /// service's HIGHEST priority for parser/render-blocking resources.
    VeryHigh = 2,
}

/// One redirect the network service followed inside a request:
/// net::RedirectInfo (net/url_request/redirect_info.h, computed by
/// RedirectInfo::ComputeRedirectInfo) with the redirect response's request
/// URL. A navigation's commit carries the chain (CommitNavigationParams::
/// redirects, WebNavigationParams::RedirectInfo) and its DocumentLoader
/// replays it in DocumentLoader::HandleRedirect (document_loader.cc:
/// 1571-1608, 2147-2149); a fetch() response's URL list ends with each
/// `new_url` (FetchManager::Loader's url_list_).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RedirectInfo {
    /// Arrival of the redirect response, before following the new URL.
    pub headers_end: Option<Instant>,
    /// The redirect response's status code (301, 302, 303, 307 or 308).
    pub status_code: i64,
    /// The redirect response's CurrentRequestUrl(): the URL redirected from.
    pub url_before_redirect: String,
    pub new_url: String,
    /// RedirectInfo::new_method (redirect_info.cc ComputeMethod).
    pub new_method: String,
    /// RedirectInfo::new_referrer after the redirect's referrer policy.
    pub new_referrer: String,
}

// cpp: http_transport/http_request.h:20-25
#[derive(Clone, Debug, Default)]
pub struct HTTPResponseData {
    /// The redirects followed before this response, in order.
    pub redirects: Vec<RedirectInfo>,
    /// Negotiated HTTP version and measured body size before content decoding.
    pub protocol: &'static str,
    pub encoded_body_length: Option<u64>,
    pub send_start: Option<Instant>,
    pub headers_end: Option<Instant>,
    pub response_end: Option<Instant>,
    pub expected_content_length: Option<u64>,
    pub headers: Vec<(String, String)>,
    pub status: i64,
    /// ResourceResponse::HttpStatusText (resource_response.cc:219-224).
    pub status_text: String,
    pub final_url: String,
    pub mime_type: String,
    pub content_dpr: Option<f64>,
    pub content_disposition: String,
    pub content_language: String,
    /// Final request referrer after all transport redirects.
    pub request_referrer: Option<String>,
    pub referrer_policy: String,
    pub content_security_policy: Vec<String>,
    pub content_security_policy_report_only: Vec<String>,
    pub response_address_space: crate::http_transport::IPAddressSpace,
    pub permissions_policy: String,
    pub feature_policy: String,
    pub document_policy: String,
    pub document_policy_report_only: String,
    pub require_document_policy: String,
    pub body: Vec<u8>,
}

// cpp: http_transport/http_request.h:27-34
pub trait HTTPRequestOperation {
    /// Main-thread receipt of response headers, independently of body EOF.
    fn HasResponseStarted(&self) -> Option<bool> {
        None
    }
    /// Explicit cancellation differs from disconnecting a keepalive receiver.
    fn CancelKeepalive(&mut self) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "HTTP keepalive cancellation producer missing",
        ))
    }
    fn DetachForKeepalive(&mut self) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "HTTP operation has no native keepalive owner",
        ))
    }

    fn SetPriority(&mut self, _priority: HTTPRequestPriority) {}
    fn Poll(&mut self) -> io::Result<Option<HTTPResponseData>>;
    fn SetWakeCallback(&mut self, _callback: crate::http_transport::HTTPWakeCallback) {}
}

pub type HTTPWakeCallback = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug)]
pub enum HTTPStreamEvent {
    Response {
        /// The redirects followed before this response (RedirectInfo).
        redirects: Vec<crate::http_transport::RedirectInfo>,
        /// The response's header fields (Content-Range, Accept-Ranges and
        /// Content-Length for a ranged media load).
        headers: Vec<(String, String)>,
        protocol: &'static str,
        send_start: Option<Instant>,
        headers_end: Option<Instant>,
        expected_content_length: Option<u64>,
        status: i64,
        final_url: String,
        content_type: String,
        content_dpr: Option<f64>,
        content_disposition: String,
        content_language: String,
        request_referrer: Option<String>,
        referrer_policy: String,
        content_security_policy: Vec<String>,
        content_security_policy_report_only: Vec<String>,
        response_address_space: crate::http_transport::IPAddressSpace,
        permissions_policy: String,
        feature_policy: String,
        document_policy: String,
        document_policy_report_only: String,
        require_document_policy: String,
    },
    /// Producer time travels with the chunk even if the client polls late.
    Data(Vec<u8>, Instant),
    /// Body bytes received before content decoding, when counted by the transport.
    Finished(Option<u64>, Instant),
}
pub trait HTTPStreamOperation {
    fn Poll(&mut self, max_bytes: usize) -> io::Result<Option<HTTPStreamEvent>>;
    fn SetWakeCallback(&mut self, callback: HTTPWakeCallback);
}

impl HTTPResponseData {
    pub(super) fn into_head(self) -> HTTPStreamEvent {
        let HTTPResponseData {
            redirects,
            headers,
            protocol,
            send_start,
            headers_end,
            expected_content_length,
            status,
            final_url,
            mime_type,
            content_dpr,
            content_disposition,
            content_language,
            request_referrer,
            referrer_policy,
            content_security_policy,
            content_security_policy_report_only,
            response_address_space,
            permissions_policy,
            feature_policy,
            document_policy,
            document_policy_report_only,
            require_document_policy,
            ..
        } = self;
        HTTPStreamEvent::Response {
            redirects,
            headers,
            protocol,
            send_start,
            headers_end,
            expected_content_length,
            status,
            final_url,
            content_type: mime_type,
            content_dpr,
            content_disposition,
            content_language,
            request_referrer,
            referrer_policy,
            content_security_policy,
            content_security_policy_report_only,
            response_address_space,
            permissions_policy,
            feature_policy,
            document_policy,
            document_policy_report_only,
            require_document_policy,
        }
    }
}

pub use network_transport::{
    HTTPPoolProvider, HTTPTransfer, HTTPTransport, WireBytes, WireHeaderName, WireRequest,
    WireResponse,
};

#[derive(Clone, Debug)]
pub struct NetworkTransport {
    factory: Arc<dyn Factory>,
    websocket: Option<Arc<dyn crate::websocket::WebSocketTransport>>,
}

pub(super) trait Factory: std::fmt::Debug + Send + Sync {
    fn client(&self, options: HTTPTransportOptions) -> io::Result<Arc<dyn Client>>;
    fn credentials(&self) -> bool;
    fn websocket(
        &self,
        _: crate::websocket::WebSocketRequest,
        _: &HTTPTransportOptions,
    ) -> io::Result<crate::websocket::WebSocketChannel> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

impl NetworkTransport {
    pub(super) fn new(backend: Arc<dyn Factory>) -> Self {
        Self { factory: backend, websocket: None }
    }

    /// Override just the message transport. HTTP policy and the choice of
    /// HTTP backend stay intact. Without this explicit opt-in, the native
    /// backend uses its own framing and HTTP-only embedders reject sockets.
    pub fn with_websocket(mut self, transport: Arc<dyn crate::websocket::WebSocketTransport>) -> Self {
        self.websocket = Some(transport);
        self
    }

    pub(super) fn credentials(&self) -> bool {
        self.factory.credentials()
    }
    pub(crate) fn websocket(
        &self,
        r: crate::websocket::WebSocketRequest,
        options: &HTTPTransportOptions,
    ) -> io::Result<crate::websocket::WebSocketChannel> {
        match &self.websocket {
            Some(transport) => transport.connect(r).map(crate::websocket::WebSocketChannel),
            None => self.factory.websocket(r, options),
        }
    }
}

pub(super) trait Client: Send + Sync {
    fn start(&self, request: &HTTPRequestData) -> io::Result<Box<dyn HTTPRequestOperation>>;
    fn stream(&self, request: &HTTPRequestData) -> io::Result<Box<dyn HTTPStreamOperation>>;
}

#[derive(Clone)]
pub struct HTTPRequestTransport(Arc<dyn Client>);
impl HTTPRequestTransport {
    pub fn new(options: HTTPTransportOptions) -> io::Result<Self> {
        if options.max_parallel_requests == 0
            || options.max_parallel_requests > tokio::sync::Semaphore::MAX_PERMITS
            || options.max_response_bytes == 0
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid HTTP limits",
            ));
        }
        let backend = options.backend.factory.clone();
        backend.client(options).map(Self)
    }
    pub fn Start(
        &mut self,
        request: &HTTPRequestData,
    ) -> io::Result<Box<dyn HTTPRequestOperation>> {
        self.0.start(request)
    }
    pub fn StartStream(
        &mut self,
        request: &HTTPRequestData,
    ) -> io::Result<Box<dyn HTTPStreamOperation>> {
        self.0.stream(request)
    }
}

pub fn StartHTTPRequest(
    request: &HTTPRequestData,
    defaults: &HTTPTransportOptions,
) -> io::Result<Box<dyn HTTPRequestOperation>> {
    HTTPRequestTransport::new(defaults.clone())?.Start(request)
}
