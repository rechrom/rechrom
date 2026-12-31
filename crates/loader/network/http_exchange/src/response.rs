//! Response values and the two ways to drive a pending HTTP operation.
use std::{io, sync::Arc, time::Instant};

// cpp: http_transport/http_request.h:20-25
#[derive(Clone, Debug, Default)]
pub struct HTTPResponseData {
    /// The redirects followed before this response, in order.
    pub redirects: Vec<crate::RedirectInfo>,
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
    pub response_address_space: crate::IPAddressSpace,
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

    fn SetPriority(&mut self, _priority: crate::HTTPRequestPriority) {}
    fn Poll(&mut self) -> io::Result<Option<HTTPResponseData>>;
    fn SetWakeCallback(&mut self, _callback: crate::HTTPWakeCallback) {}
}

pub type HTTPWakeCallback = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug)]
pub enum HTTPStreamEvent {
    Response {
        /// The redirects followed before this response (RedirectInfo).
        redirects: Vec<crate::RedirectInfo>,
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
        response_address_space: crate::IPAddressSpace,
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
    pub fn into_head(self) -> HTTPStreamEvent {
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
