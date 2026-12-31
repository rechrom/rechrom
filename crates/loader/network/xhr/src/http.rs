pub use http_client::HTTPStreamEvent;
use http_client::{
    HTTPRequestOperation, HTTPRequestTransport, HTTPTransportOptions, StartHTTPRequest,
};
use std::io;
use url_loader::{FetchCredentialsMode, FetchMode, FetchOrigin, FetchRedirectMode};
use weborigin::content_security_policy::CSPRequestContext;
use xhr_contracts::*;

// Optional document-sequence observations at the raw HTTP boundary, before
// ResponseFilter applies the script-visible CORS projection. The observer
// borrows each chunk, and never owns a network operation.
pub enum TransferEvent<'a> {
    Response(&'a http_client::HTTPResponseData),
    Stream(&'a http_client::HTTPStreamEvent),
    Failed(&'a io::Error),
    Canceled,
}
pub type TransferCallback = Box<dyn FnMut(TransferEvent<'_>)>;
pub type TransferObserver = Box<dyn Fn(&XMLHttpRequestData) -> Option<TransferCallback>>;

fn report<T>(callback: &mut Option<TransferCallback>, result: io::Result<T>) -> io::Result<T> {
    result.inspect_err(|error| {
        if let Some(mut callback) = callback.take() {
            callback(TransferEvent::Failed(error));
        }
    })
}

struct Operation {
    callback: Option<TransferCallback>,
    head: bool,
    filter: Option<ResponseFilter>,
    request: Box<dyn HTTPRequestOperation>,
}

struct ResponseFilter {
    origin: FetchOrigin,
    mode: FetchMode,
    credentials: FetchCredentialsMode,
    redirect: FetchRedirectMode,
}

impl ResponseFilter {
    fn ForScript(request: &XMLHttpRequestData) -> Option<Self> {
        let fetch = request.fetch.as_ref()?;
        if !matches!(
            fetch.context,
            CSPRequestContext::Fetch | CSPRequestContext::XMLHttpRequest
        ) {
            return None;
        }
        Some(Self {
            origin: fetch.requestor_origin.clone(),
            mode: fetch.mode,
            credentials: fetch.credentials,
            redirect: fetch.redirect,
        })
    }

    // Blink core/fetch/fetch_response_data.cc:62-139. Filter once for Fetch
    // and XHR, after the network service has applied cookies and checked CORS.
    fn Apply(&self, response: &mut XMLHttpResponseData) {
        let cross_origin = response
            .url_list
            .iter()
            .any(|url| !self.origin.IsSameOrigin(url));
        let manual = self.redirect == FetchRedirectMode::Manual
            && matches!(response.status, 301 | 302 | 303 | 307 | 308)
            && response
                .headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("location"));
        if manual || (cross_origin && self.mode == FetchMode::NoCors) {
            *response = if manual {
                XMLHttpResponseData {
                    response_type: FetchResponseType::OpaqueRedirect,
                    final_url: std::mem::take(&mut response.final_url),
                    url_list: std::mem::take(&mut response.url_list),
                    ..Default::default()
                }
            } else {
                XMLHttpResponseData {
                    response_type: FetchResponseType::Opaque,
                    ..Default::default()
                }
            };
            return;
        }
        response
            .headers
            .retain(|(name, _)| !cors::IsForbiddenResponseHeaderName(name));
        if cross_origin && self.mode == FetchMode::Cors {
            response.response_type = FetchResponseType::Cors;
            let exposed: Vec<String> = response
                .headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case("access-control-expose-headers"))
                .flat_map(|(_, v)| v.split(','))
                .map(|s| s.trim().to_ascii_lowercase())
                .collect();
            let wildcard = self.credentials != FetchCredentialsMode::Include
                && exposed.iter().any(|k| k == "*");
            response.headers.retain(|(k, _)| {
                wildcard
                    || cors::IsSafelistedResponseHeader(k)
                    || exposed.iter().any(|name| k.eq_ignore_ascii_case(name))
            });
        }
    }
}

// cpp: xhr_transport/http_xml_http_request.cc:17-24
// cpp: xhr_transport/http_xml_http_request.cc:44-51
impl XMLHttpRequestOperation for Operation {
    fn Cancel(&mut self) {
        if let Some(mut callback) = self.callback.take() {
            callback(TransferEvent::Canceled);
        }
        let _ = self.request.CancelKeepalive();
    }

    fn Poll(&mut self) -> io::Result<Option<XMLHttpResponseData>> {
        Ok(
            report(&mut self.callback, self.request.Poll())?.map(|response| {
                if let Some(mut callback) = self.callback.take() {
                    callback(TransferEvent::Response(&response));
                }
                // FetchManager::Loader's url_list_: the request URL, then each
                // redirect's new URL (WillFollowRedirect, fetch_manager.cc:646,
                // 694), handed to the response (:762).
                let url_list = match response.redirects.first() {
                    Some(first) => std::iter::once(first.url_before_redirect.clone())
                        .chain(
                            response
                                .redirects
                                .iter()
                                .map(|redirect| redirect.new_url.clone()),
                        )
                        .collect(),
                    None => vec![response.final_url.clone()],
                };
                let mut result = XMLHttpResponseData {
                    response_type: FetchResponseType::Basic,
                    head: self.head,
                    expected_content_length: response.expected_content_length,
                    headers: response.headers,
                    status: response.status,
                    // FetchResponseData::InitFromResourceResponse (fetch_response_data.cc:
                    // 307-321) and XMLHttpRequest::statusText (xml_http_request.cc:1638-1646).
                    status_text: response.status_text,
                    final_url: response.final_url,
                    url_list,
                    mime_type: response.mime_type,
                    body: response.body,
                };
                if let Some(filter) = &self.filter {
                    filter.Apply(&mut result);
                }
                result
            }),
        )
    }
    /// The HTTP request's completion wake (HTTPRequestOperation::
    /// SetWakeCallback replays it when the request is already ready).
    fn SetWakeCallback(&mut self, callback: url_loader::URLWakeCallback) {
        self.request.SetWakeCallback(callback);
    }
}

// cpp: xhr_transport/http_xml_http_request.cc:11-31
// cpp: xhr_transport/http_xml_http_request.h:8-9
pub fn StartHTTPXMLHttpRequest(
    request: &XMLHttpRequestData,
    defaults: &HTTPTransportOptions,
) -> io::Result<Box<dyn XMLHttpRequestOperation>> {
    Ok(Box::new(Operation {
        callback: None,
        head: request.method == "HEAD",
        filter: ResponseFilter::ForScript(request),
        request: StartHTTPRequest(request, defaults)?,
    }))
}

/// A streamed HTTP load (HTTPRequestTransport::StartStream) as an
/// XMLHttpStreamOperation.
struct StreamOperation {
    callback: Option<TransferCallback>,
    stream: Box<dyn http_client::HTTPStreamOperation>,
}

impl XMLHttpStreamOperation for StreamOperation {
    fn Poll(&mut self, max_bytes: usize) -> io::Result<Option<XMLHttpStreamEvent>> {
        use http_client::HTTPStreamEvent;
        let result = report(&mut self.callback, self.stream.Poll(max_bytes))?;
        if let (Some(callback), Some(event)) = (&mut self.callback, &result) {
            callback(TransferEvent::Stream(event));
        }
        Ok(result.map(|event| match event {
            HTTPStreamEvent::Response {
                status,
                final_url,
                content_type,
                headers,
                ..
            } => XMLHttpStreamEvent::Response {
                status,
                final_url,
                content_type,
                headers,
            },
            HTTPStreamEvent::Data(bytes, _) => XMLHttpStreamEvent::Data(bytes),
            HTTPStreamEvent::Finished(..) => XMLHttpStreamEvent::Finished,
        }))
    }
    fn SetWakeCallback(&mut self, callback: url_loader::URLWakeCallback) {
        self.stream.SetWakeCallback(callback);
    }
}

/// Adapts the selected HTTP operations to script. Only the script-facing
/// response is filtered. Raw events continue to reach the observer first.
pub struct HTTPXMLHttpRequestTransport {
    observer: Option<TransferObserver>,
    transport: HTTPRequestTransport,
    sockets: http_client::websocket::WebSockets,
    cookie_store: Option<std::sync::Arc<cookies::CookieMonster>>,
}
// cpp: xhr_transport/http_xml_http_request.cc:39-59
impl XMLHttpRequestTransport for HTTPXMLHttpRequestTransport {
    fn Start(
        &mut self,
        request: &XMLHttpRequestData,
    ) -> io::Result<Box<dyn XMLHttpRequestOperation>> {
        let mut callback = self.observer.as_ref().and_then(|observe| observe(request));
        Ok(Box::new(Operation {
            request: report(&mut callback, self.transport.Start(request))?,
            callback,
            head: request.method == "HEAD",
            filter: ResponseFilter::ForScript(request),
        }))
    }
    fn RestrictedCookieManager(&self) -> Option<cookies::RestrictedCookieManager> {
        self.cookie_store
            .clone()
            .map(cookies::RestrictedCookieManager::new)
    }
    fn StartStream(
        &mut self,
        request: &XMLHttpRequestData,
    ) -> io::Result<Box<dyn XMLHttpStreamOperation>> {
        let mut callback = self.observer.as_ref().and_then(|observe| observe(request));
        Ok(Box::new(StreamOperation {
            stream: report(&mut callback, self.transport.StartStream(request))?,
            callback,
        }))
    }
    fn StartWebSocket(
        &mut self,
        request: websocket::WebSocketRequest,
    ) -> io::Result<websocket::WebSocketChannel> {
        self.sockets.open(request)
    }
}

// cpp: xhr_transport/http_xml_http_request.cc:33-38,63-64
// cpp: xhr_transport/http_xml_http_request.h:10-11
pub fn CreateHTTPXMLHttpRequestTransport(
    defaults: &HTTPTransportOptions,
) -> io::Result<Box<dyn XMLHttpRequestTransport>> {
    CreateObservedHTTPTransport(defaults, None)
}

pub fn CreateObservedHTTPTransport(
    defaults: &HTTPTransportOptions,
    observer: Option<TransferObserver>,
) -> io::Result<Box<dyn XMLHttpRequestTransport>> {
    Ok(Box::new(HTTPXMLHttpRequestTransport::new(
        defaults, observer,
    )?))
}

impl HTTPXMLHttpRequestTransport {
    /// Select HTTP, WebSocket and cookies together from one network context.
    pub fn new(
        defaults: &HTTPTransportOptions,
        observer: Option<TransferObserver>,
    ) -> io::Result<Self> {
        Ok(Self {
            transport: HTTPRequestTransport::new(defaults.clone())?,
            sockets: http_client::websocket::WebSockets::new(defaults)?,
            cookie_store: defaults.cookie_store.clone(),
            observer,
        })
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    #[test]
    fn http_adapter_preserves_request_and_response_bytes() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/endpoint", server.local_addr().unwrap());
        let served = std::thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut input = Vec::new();
            let mut buffer = [0; 4096];
            loop {
                let count = socket.read(&mut buffer).unwrap();
                assert!(count > 0);
                input.extend_from_slice(&buffer[..count]);
                if let Some(end) = input.windows(4).position(|w| w == b"\r\n\r\n") {
                    if input.len() >= end + 4 + 3 {
                        break;
                    }
                }
            }
            let headers = String::from_utf8_lossy(&input).to_ascii_lowercase();
            assert!(headers.starts_with("post /endpoint http/"));
            assert!(headers.contains("x-probe: adapter"));
            assert!(headers.contains("referer: https://example.test/"));
            assert!(input.ends_with(&[0, 255, b'x']));
            socket.write_all(b"HTTP/1.1 201 Created\r\nContent-Type: application/octet-stream\r\nContent-Length: 3\r\nConnection: close\r\n\r\n\0\xffx").unwrap();
        });
        let options = HTTPTransportOptions {
            backend: http_client::NetworkTransport::pooled(std::sync::Arc::new(
                platform_http::Sockets,
            )),
            timeout_ms: 3000,
            max_retries: 0,
            ..Default::default()
        };
        let mut transport = CreateHTTPXMLHttpRequestTransport(&options).unwrap();
        let mut operation = transport
            .Start(&XMLHttpRequestData {
                method: "POST".into(),
                url: url.clone(),
                referrer: "https://example.test/".into(),
                body: vec![0, 255, b'x'],
                headers: vec![("X-Probe".into(), "adapter".into())],
                ..Default::default()
            })
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let response = loop {
            if let Some(response) = operation.Poll().unwrap() {
                break response;
            }
            assert!(Instant::now() < deadline, "response remained pending");
            std::thread::sleep(Duration::from_millis(1));
        };
        served.join().unwrap();
        assert_eq!(response.status, 201);
        assert_eq!(response.final_url, url);
        assert_eq!(response.mime_type, "application/octet-stream");
        assert_eq!(response.body, vec![0, 255, b'x']);
    }
}
