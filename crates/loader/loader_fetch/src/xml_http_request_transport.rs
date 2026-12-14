use std::io;

// cpp: xhr_transport/xml_http_request_transport.h:17-23
#[derive(Clone, Default)]
pub struct XMLHttpRequestData {
    pub method: String,
    pub url: String,
    pub referrer: String,
    pub body: Vec<u8>,
    pub headers: Vec<(String, String)>,
}

// cpp: xhr_transport/xml_http_request_transport.h:25-30
#[derive(Clone, Default)]
pub struct XMLHttpResponseData {
    pub expected_content_length: Option<u64>,
    pub headers: Vec<(String, String)>,
    pub status: i64,
    pub final_url: String,
    pub mime_type: String,
    pub body: Vec<u8>,
}

// cpp: xhr_transport/xml_http_request_transport.h:35-46
pub trait XMLHttpRequestOperation {
    fn Poll(&mut self) -> io::Result<Option<XMLHttpResponseData>>;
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
    fn RestrictedCookieManager(
        &self,
    ) -> Option<loader_network::cookies::RestrictedCookieManager> {
        None
    }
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
    fn RestrictedCookieManager(
        &self,
    ) -> Option<loader_network::cookies::RestrictedCookieManager> {
        self.0.borrow().RestrictedCookieManager()
    }
}
