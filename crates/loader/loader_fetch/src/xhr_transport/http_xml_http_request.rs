use crate::xhr_transport::xml_http_request_transport::*;
use loader_network::http_transport::{
    HTTPRequestData, HTTPRequestOperation, HTTPRequestTransport, HTTPTransportOptions,
    StartHTTPRequest,
};
use std::io;

struct Operation {
    request: Box<dyn HTTPRequestOperation>,
}

// cpp: xhr_transport/http_xml_http_request.cc:17-24
// cpp: xhr_transport/http_xml_http_request.cc:44-51
impl XMLHttpRequestOperation for Operation {
    fn Poll(&mut self) -> io::Result<Option<XMLHttpResponseData>> {
        Ok(self.request.Poll()?.map(|response| {
            // FetchManager::Loader's url_list_: the request URL, then each
            // redirect's new URL (WillFollowRedirect, fetch_manager.cc:646,
            // 694), handed to the response (:762).
            let url_list = match response.redirects.first() {
                Some(first) => std::iter::once(first.url_before_redirect.clone())
                    .chain(response.redirects.iter().map(|redirect| redirect.new_url.clone()))
                    .collect(),
                None => vec![response.final_url.clone()],
            };
            XMLHttpResponseData {
                expected_content_length: response.expected_content_length,
                headers: response.headers,
                status: response.status,
                status_text: String::new(),
                final_url: response.final_url,
                url_list,
                mime_type: response.mime_type,
                body: response.body,
            }
        }))
    }
    /// The HTTP request's completion wake (HTTPRequestOperation::
    /// SetWakeCallback replays it when the request is already ready).
    fn SetWakeCallback(&mut self, callback: loader_network::URLWakeCallback) {
        self.request.SetWakeCallback(callback);
    }
}

fn HTTPRequest(request: &XMLHttpRequestData) -> HTTPRequestData {
    HTTPRequestData {
        method: request.method.clone(),
        url: request.url.clone(),
        referrer: request.referrer.clone(),
        body: request.body.clone(),
        headers: request.headers.clone(),
        ..HTTPRequestData::default()
    }
}

// cpp: xhr_transport/http_xml_http_request.cc:11-31
// cpp: xhr_transport/http_xml_http_request.h:8-9
pub fn StartHTTPXMLHttpRequest(
    request: &XMLHttpRequestData,
    defaults: &HTTPTransportOptions,
) -> io::Result<Box<dyn XMLHttpRequestOperation>> {
    Ok(Box::new(Operation {
        request: StartHTTPRequest(&HTTPRequest(request), defaults)?,
    }))
}

/// A streamed HTTP load (HTTPRequestTransport::StartStream) as an
/// XMLHttpStreamOperation.
struct StreamOperation {
    stream: Box<dyn loader_network::http_transport::HTTPStreamOperation>,
}

impl XMLHttpStreamOperation for StreamOperation {
    fn Poll(&mut self, max_bytes: usize) -> io::Result<Option<XMLHttpStreamEvent>> {
        use loader_network::http_transport::HTTPStreamEvent;
        Ok(self.stream.Poll(max_bytes)?.map(|event| match event {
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
            HTTPStreamEvent::Data(bytes) => XMLHttpStreamEvent::Data(bytes),
            HTTPStreamEvent::Finished => XMLHttpStreamEvent::Finished,
        }))
    }
    fn SetWakeCallback(&mut self, callback: loader_network::URLWakeCallback) {
        self.stream.SetWakeCallback(callback);
    }
}

struct Transport {
    transport: HTTPRequestTransport,
    /// The network context's options (WebSocket connections share its user
    /// agent, accept language, cookie store and connect timeout).
    options: HTTPTransportOptions,
    /// The options' cookie store, shared with every transport built from
    /// the same options.
    cookie_store: Option<std::sync::Arc<loader_network::cookies::CookieMonster>>,
}
// cpp: xhr_transport/http_xml_http_request.cc:39-59
impl XMLHttpRequestTransport for Transport {
    fn Start(
        &mut self,
        request: &XMLHttpRequestData,
    ) -> io::Result<Box<dyn XMLHttpRequestOperation>> {
        Ok(Box::new(Operation {
            request: self.transport.Start(&HTTPRequest(request))?,
        }))
    }
    fn RestrictedCookieManager(
        &self,
    ) -> Option<loader_network::cookies::RestrictedCookieManager> {
        self.cookie_store
            .clone()
            .map(loader_network::cookies::RestrictedCookieManager::new)
    }
    fn StartStream(
        &mut self,
        request: &XMLHttpRequestData,
    ) -> io::Result<Box<dyn XMLHttpStreamOperation>> {
        Ok(Box::new(StreamOperation {
            stream: self.transport.StartStream(&HTTPRequest(request))?,
        }))
    }
    fn StartWebSocket(
        &mut self,
        request: loader_network::websocket::WebSocketRequest,
    ) -> io::Result<loader_network::websocket::WebSocketChannel> {
        loader_network::websocket::StartWebSocket(request, &self.options)
    }
}

// cpp: xhr_transport/http_xml_http_request.cc:33-38,63-64
// cpp: xhr_transport/http_xml_http_request.h:10-11
pub fn CreateHTTPXMLHttpRequestTransport(
    defaults: &HTTPTransportOptions,
) -> io::Result<Box<dyn XMLHttpRequestTransport>> {
    Ok(Box::new(Transport {
        transport: HTTPRequestTransport::new(defaults.clone())?,
        options: defaults.clone(),
        cookie_store: defaults.cookie_store.clone(),
    }))
}

#[cfg(test)]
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
