//! Response headers, bounded body chunks, and a single terminal notification.
#![allow(non_snake_case)]
use crate::{URLLoadOperation, URLResponse};
use std::{io, sync::Arc};

pub type URLWakeCallback = Arc<dyn Fn() + Send + Sync>;
#[derive(Clone, Debug, Default)]
pub struct URLResponseHead {
    pub protocol: &'static str,
    pub headers: Vec<(String, String)>,
    pub send_start: Option<std::time::Instant>,
    pub headers_end: Option<std::time::Instant>,
    pub expected_content_length: Option<u64>,
    /// The redirects followed before this response, in order (a
    /// navigation's CommitNavigationParams::redirects).
    pub redirects: Vec<crate::RedirectInfo>,
    pub final_url: String,
    pub status_code: i64,
    pub mime_type: String,
    pub content_dpr: Option<f64>,
    pub content_disposition: String,
    pub content_language: String,
    /// ResourceResponse::HttpHeaderField(Refresh), consumed at document commit.
    pub refresh: String,
    pub text_encoding: String,
    pub request_referrer: Option<String>,
    pub referrer_policy: Option<crate::ReferrerPolicy>,
    pub content_security_policy: Vec<String>,
    pub content_security_policy_report_only: Vec<String>,
    pub response_address_space: crate::IPAddressSpace,
    pub permissions_policy: String,
    pub feature_policy: String,
    pub document_policy: String,
    pub document_policy_report_only: String,
    pub require_document_policy: String,
}
#[derive(Debug)]
pub enum URLLoadEvent {
    Response(URLResponseHead),
    Data(Vec<u8>),
    Finished,
}
pub trait URLStreamOperation {
    /// Producer timestamp for the last data or completion event. Completion
    /// also reports the body size before content decoding, when measured.
    fn BodyProgress(&self) -> (Option<std::time::Instant>, Option<u64>) {
        (None, None)
    }
    /// Never waits. Data events contain at most max_bytes bytes. Dropping the
    /// operation cancels delivery, including a producer blocked by backpressure.
    fn Poll(&mut self, max_bytes: usize) -> io::Result<Option<URLLoadEvent>>;
    fn SetWakeCallback(&mut self, _callback: URLWakeCallback) {}
}
impl URLResponse {
    pub fn Head(&self) -> URLResponseHead {
        URLResponseHead {
            protocol: self.protocol,
            headers: self.headers.clone(),
            send_start: self.send_start,
            headers_end: self.headers_end,
            expected_content_length: self.expected_content_length,
            redirects: self.redirects.clone(),
            final_url: self.final_url.clone(),
            status_code: self.status_code,
            mime_type: self.mime_type.clone(),
            content_dpr: self.content_dpr,
            content_disposition: self.content_disposition.clone(),
            content_language: self.content_language.clone(),
            refresh: self.refresh.clone(),
            text_encoding: self.text_encoding.clone(),
            request_referrer: self.request_referrer.clone(),
            referrer_policy: self.referrer_policy,
            content_security_policy: self.content_security_policy.clone(),
            content_security_policy_report_only: self.content_security_policy_report_only.clone(),
            response_address_space: self.response_address_space,
            permissions_policy: self.permissions_policy.clone(),
            feature_policy: self.feature_policy.clone(),
            document_policy: self.document_policy.clone(),
            document_policy_report_only: self.document_policy_report_only.clone(),
            require_document_policy: self.require_document_policy.clone(),
        }
    }
}

/// Compatibility for application-defined complete-response loaders and
/// already resident data:/memory: input. HTTP and file: override this adapter.
pub struct BufferedURLStream {
    operation: Option<Box<dyn URLLoadOperation>>,
    response: Option<URLResponse>,
    offset: usize,
    finished: bool,
}
impl BufferedURLStream {
    pub fn new(operation: Box<dyn URLLoadOperation>) -> Self {
        Self {
            operation: Some(operation),
            response: None,
            offset: 0,
            finished: false,
        }
    }
}
impl URLStreamOperation for BufferedURLStream {
    fn Poll(&mut self, max_bytes: usize) -> io::Result<Option<URLLoadEvent>> {
        if max_bytes == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "body budget must be positive",
            ));
        }
        if self.finished {
            return Ok(None);
        }
        if let Some(operation) = &mut self.operation {
            let Some(response) = operation.Poll()? else {
                return Ok(None);
            };
            let head = response.Head();
            self.response = Some(response);
            self.operation.take();
            return Ok(Some(URLLoadEvent::Response(head)));
        }
        let response = self.response.as_ref().expect("response precedes body");
        if self.offset < response.body.len() {
            let end = response
                .body
                .len()
                .min(self.offset.saturating_add(max_bytes));
            let data = response.body[self.offset..end].to_vec();
            self.offset = end;
            return Ok(Some(URLLoadEvent::Data(data)));
        }
        self.response.take();
        self.finished = true;
        Ok(Some(URLLoadEvent::Finished))
    }

    fn SetWakeCallback(&mut self, callback: URLWakeCallback) {
        if let Some(operation) = &mut self.operation {
            operation.SetWakeCallback(callback);
        } else {
            callback();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ready(Option<URLResponse>);
    impl URLLoadOperation for Ready {
        fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
            Ok(self.0.take())
        }
    }

    #[test]
    fn buffered_adapter_delivers_policy_metadata_before_body() {
        let policies = vec!["img-src 'self'".into(), "default-src https:".into()];
        let response = URLResponse {
            referrer_policy: Some(crate::ReferrerPolicy::NoReferrer),
            content_security_policy: policies.clone(),
            body: vec![42],
            ..Default::default()
        };
        let mut stream = BufferedURLStream::new(Box::new(Ready(Some(response))));
        let Some(URLLoadEvent::Response(head)) = stream.Poll(1).unwrap() else {
            panic!("response headers must precede body");
        };
        assert_eq!(
            head.referrer_policy,
            Some(crate::ReferrerPolicy::NoReferrer)
        );
        assert_eq!(head.content_security_policy, policies);
        assert!(matches!(stream.Poll(1).unwrap(), Some(URLLoadEvent::Data(data)) if data == [42]));
    }
}

#[cfg(test)]
mod supplied_loader {
    use super::*;
    use crate::{URLLoader, URLRequest};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Supplied(Arc<AtomicUsize>);
    impl URLLoader for Supplied {
        fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
            assert_eq!(request.url, "memory:document");
            Ok(Box::new(Transfer {
                releases: self.0.clone(),
                pending: true,
            }))
        }
    }

    struct Transfer {
        releases: Arc<AtomicUsize>,
        pending: bool,
    }
    impl Drop for Transfer {
        fn drop(&mut self) {
            self.releases.fetch_add(1, Ordering::SeqCst);
        }
    }
    impl URLLoadOperation for Transfer {
        fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
            if std::mem::take(&mut self.pending) {
                return Ok(None);
            }
            Ok(Some(URLResponse {
                final_url: "memory:document".into(),
                body: vec![1, 2, 3],
                ..Default::default()
            }))
        }
        fn SetWakeCallback(&mut self, callback: URLWakeCallback) {
            callback();
        }
    }

    #[test]
    fn supplied_loader_stream_preserves_wake_bounds_eof_and_cancellation() {
        let releases = Arc::new(AtomicUsize::new(0));
        let mut loader: Box<dyn URLLoader> = Box::new(Supplied(releases.clone()));
        let request = URLRequest {
            url: "memory:document".into(),
            ..Default::default()
        };
        let mut cancelled = loader.LoadStream(&request).unwrap();
        assert!(cancelled.Poll(2).unwrap().is_none());
        drop(cancelled);
        assert_eq!(releases.load(Ordering::SeqCst), 1);

        let mut stream = loader.LoadStream(&request).unwrap();
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = wakes.clone();
        stream.SetWakeCallback(Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        assert!(stream.Poll(2).unwrap().is_none());
        assert!(matches!(stream.Poll(2).unwrap(), Some(URLLoadEvent::Response(head)) if head.final_url == request.url));
        assert_eq!(releases.load(Ordering::SeqCst), 2);
        assert!(matches!(stream.Poll(2).unwrap(), Some(URLLoadEvent::Data(data)) if data == [1, 2]));
        assert!(matches!(stream.Poll(2).unwrap(), Some(URLLoadEvent::Data(data)) if data == [3]));
        assert!(matches!(stream.Poll(2).unwrap(), Some(URLLoadEvent::Finished)));
        assert!(stream.Poll(2).unwrap().is_none());
        drop(stream);
        assert_eq!(releases.load(Ordering::SeqCst), 2);
    }
}
