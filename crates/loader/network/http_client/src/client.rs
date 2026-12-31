//! HTTP operations shared by the native client and embedder transports.
use super::HTTPTransportOptions;
use std::{io, sync::Arc, thread, time::Duration};

pub use url_loader::{HTTPRequestData, HTTPRequestPriority, RedirectInfo};

pub use http_exchange::{
    HTTPRequestOperation, HTTPResponseData, HTTPStreamEvent, HTTPStreamOperation, HTTPWakeCallback,
};
pub use network_transport::{
    HTTPPoolProvider, HTTPTransfer, HTTPTransport, WireBytes, WireHeaderName, WireRequest,
    WireResponse,
};

#[derive(Clone, Debug)]
pub struct NetworkTransport {
    factory: Arc<dyn Factory>,
    pub(crate) sockets: Option<crate::websocket::Sockets>,
}

pub(super) trait Factory: std::fmt::Debug + Send + Sync {
    fn client(&self, options: HTTPTransportOptions) -> io::Result<Arc<dyn Client>>;
    fn credentials(&self) -> bool;
}

impl NetworkTransport {
    pub(super) fn new(
        factory: Arc<dyn Factory>,
        sockets: Option<crate::websocket::Sockets>,
    ) -> Self {
        Self { factory, sockets }
    }

    /// Override just the message transport. HTTP policy and the choice of
    /// HTTP backend stay intact. Without this explicit opt-in, the native
    /// backend uses its own framing and HTTP-only embedders reject sockets.
    pub fn with_websocket(
        mut self,
        transport: Arc<dyn crate::websocket::WebSocketTransport>,
    ) -> Self {
        self.sockets = Some(crate::websocket::Sockets::Host(transport));
        self
    }

    pub(super) fn credentials(&self) -> bool {
        self.factory.credentials()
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

pub type Response = HTTPResponseData;

// The static renderer's synchronous adapter waits for the package's
// nonblocking operation. It does not alter transport admission or retries.
pub fn GetResponse(url: &str, options: &HTTPTransportOptions) -> io::Result<Response> {
    let request = HTTPRequestData {
        method: "GET".to_owned(),
        url: url.to_owned(),
        ..HTTPRequestData::default()
    };
    let mut operation = StartHTTPRequest(&request, options)?;
    loop {
        if let Some(response) = operation.Poll()? {
            return Ok(response);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

pub fn Get(url: &str, options: &HTTPTransportOptions) -> io::Result<Vec<u8>> {
    Ok(GetResponse(url, options)?.body)
}
