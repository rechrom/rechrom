//! Socket implementation of HTTPTransport. Hyper, TLS configuration, proxy
//! authentication and connection metadata are private to this provider.
#![allow(non_upper_case_globals)]
use crate::proxy_connector::EnvironmentConnector;
use bytes::Bytes;
use http_body_util::Full;
use hyper::body::Body;
use hyper::{header, Request, Uri};
use hyper_util::client::legacy::{
    connect::{CaptureSendStart, CheckConnection, Connected, ConnectionCheck},
    Client,
};
use hyper_util::client::proxy::matcher::Matcher;
use hyper_util::rt::{TokioExecutor, TokioTimer};
use network_transport::*;
use rustls::pki_types::{pem::PemObject, CertificateDer};
use std::{
    error::Error,
    path::Path,
    sync::OnceLock,
    task::{Context, Poll},
};
use std::{future::Future, io, pin::Pin, sync::Arc, time::Duration};

use tower_service::Service;

type BoxError = Box<dyn Error + Send + Sync>;

// Chromium: net/http/http_network_session.h:73. Hyper's legacy client
// advertises a 16 KiB HTTP/2 header-list limit by default, which rejects
// legitimate responses with large policy/reporting headers before their
// response head can be published (notably YouTube). Match Chromium's network
// session limit instead of treating those headers as a protocol error.
const kSpdyMaxHeaderListSize: u32 = 256 * 1024;

#[derive(Clone)]
struct HTTPClient {
    inner: Client<ConnectTimeout<EnvironmentConnector>, Full<Bytes>>,
    proxy: Arc<Matcher>,
}

impl HTTPClient {
    async fn request(
        &self,
        mut request: Request<Full<Bytes>>,
    ) -> Result<hyper::Response<hyper::body::Incoming>, hyper_util::client::legacy::Error> {
        // Proxy credentials belong on plain HTTP proxy requests or CONNECT,
        // never on the request sent inside a TLS tunnel to the origin.
        let auth = self
            .proxy
            .intercept(request.uri())
            .filter(|proxy| {
                request.uri().scheme_str() == Some("http")
                    && matches!(proxy.uri().scheme_str(), Some("http" | "https"))
            })
            .and_then(|proxy| proxy.basic_auth().cloned());
        request.headers_mut().remove(header::PROXY_AUTHORIZATION);
        if let Some(auth) = auth {
            request
                .headers_mut()
                .insert(header::PROXY_AUTHORIZATION, auth);
        }
        self.inner.request(request).await
    }
}

// Bound DNS, TCP and the TLS handshake, rather than timing out a server that
// has already connected but has not sent its response headers yet.
#[derive(Clone)]
struct ConnectTimeout<C> {
    inner: C,
    timeout: Option<Duration>,
}

impl<C> Service<Uri> for ConnectTimeout<C>
where
    C: Service<Uri> + Send,
    C::Future: Send + 'static,
    C::Response: Send + 'static,
    C::Error: Into<BoxError>,
{
    type Response = C::Response;
    type Error = BoxError;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, BoxError>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx).map_err(Into::into)
    }

    fn call(&mut self, uri: Uri) -> Self::Future {
        let future = self.inner.call(uri);
        let timeout = self.timeout;
        Box::pin(async move {
            match timeout {
                Some(timeout) => tokio::time::timeout(timeout, future)
                    .await
                    .map_err(|_| {
                        Box::new(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "HTTP connect timeout",
                        )) as BoxError
                    })?
                    .map_err(Into::into),
                None => future.await.map_err(Into::into),
            }
        })
    }
}

pub fn root_certificates(certificate_file: Option<&Path>) -> io::Result<rustls::RootCertStore> {
    let mut roots =
        rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(path) = certificate_file {
        // Honor the host's explicit CA configuration without modifying its trust
        // store or relaxing certificate/hostname verification.
        let certificates = CertificateDer::pem_file_iter(path).map_err(|error| {
            io::Error::other(format!("SSL_CERT_FILE could not be read: {error}"))
        })?;
        let mut count = 0;
        for certificate in certificates {
            let certificate = certificate.map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("SSL_CERT_FILE contains invalid PEM: {error}"),
                )
            })?;
            roots.add(certificate).map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("SSL_CERT_FILE contains an invalid certificate: {error}"),
                )
            })?;
            count += 1;
        }
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "SSL_CERT_FILE contains no certificates",
            ));
        }
    }
    Ok(roots)
}

/// The TLS client configuration of a wss: connection (the network context's
/// SSLConfig, shared with the HTTP client's roots: webpki roots plus
/// SSL_CERT_FILE), advertising only HTTP/1.1, over which the WebSocket
/// opening handshake runs (net/websockets/websocket_stream.cc requests
/// HTTP/1.1 for a basic handshake). Built once per process.
pub(crate) fn websocket_tls_config() -> io::Result<Arc<rustls::ClientConfig>> {
    static CONFIG: OnceLock<Result<Arc<rustls::ClientConfig>, String>> = OnceLock::new();
    let config = CONFIG.get_or_init(|| {
        let certificate_file = std::env::var_os("SSL_CERT_FILE");
        let roots = root_certificates(certificate_file.as_deref().map(Path::new))
            .map_err(|error| error.to_string())?;
        let mut config =
            rustls::ClientConfig::builder_with_provider(Arc::new(rustls_rustcrypto::provider()))
                .with_safe_default_protocol_versions()
                .map_err(|error| error.to_string())?
                .with_root_certificates(roots)
                .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Arc::new(config))
    });
    match config {
        Ok(config) => Ok(config.clone()),
        Err(error) => Err(io::Error::other(error.clone())),
    }
}

fn build_client_with_proxy(
    roots: rustls::RootCertStore,
    timeout: Option<Duration>,
    proxy: Matcher,
) -> io::Result<HTTPClient> {
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(rustls_rustcrypto::provider()))
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let proxy = Arc::new(proxy);
    let connector = ConnectTimeout {
        inner: EnvironmentConnector::new(tls, proxy.clone()),
        timeout,
    };

    let client = Client::builder(TokioExecutor::new())
        .pool_timer(TokioTimer::new())
        .timer(TokioTimer::new())
        // Chromium grows HTTP/2 receive windows with observed bandwidth and
        // consumption. Hyper's fixed defaults can starve later multiplexed
        // streams after headers when a page starts many large assets at once.
        .http2_adaptive_window(true)
        .http2_max_header_list_size(kSpdyMaxHeaderListSize)
        .build(connector);
    Ok(HTTPClient {
        inner: client,
        proxy,
    })
}

fn network_error(error: &(dyn Error + 'static)) -> io::Error {
    let mut current = Some(error);
    let mut message = Vec::new();
    let mut retryable = false;
    let mut invalid_tls = false;
    let mut blocked_by_policy = false;
    while let Some(error) = current {
        message.push(error.to_string());
        if error.is::<rustls::Error>() {
            invalid_tls = true;
        }
        if let Some(error) = error.downcast_ref::<io::Error>() {
            blocked_by_policy |= matches!(
                error.kind(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::Unsupported
            );
            invalid_tls |= error
                .get_ref()
                .is_some_and(|inner| inner.is::<rustls::Error>());
            retryable |= matches!(
                error.kind(),
                io::ErrorKind::TimedOut
                    | io::ErrorKind::ConnectionRefused
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::BrokenPipe
                    | io::ErrorKind::NotFound
            );
        }
        if let Some(error) = error.downcast_ref::<hyper::Error>() {
            retryable |= error.is_incomplete_message() || error.is_closed();
        }
        if let Some(error) = error.downcast_ref::<hyper_util::client::legacy::Error>() {
            retryable |= error.is_connect();
        }
        // io::Error::source() skips the boxed inner error itself. Inspect it
        // explicitly so nested connector IO wrappers retain TLS error types.
        current = error
            .downcast_ref::<io::Error>()
            .and_then(|io| io.get_ref().map(|inner| inner as &(dyn Error + 'static)))
            .or_else(|| error.source());
    }
    let message = message.join(": ");
    if retryable && !invalid_tls && !blocked_by_policy {
        io::Error::other(TransientFailure(message))
    } else {
        io::Error::other(message)
    }
}

#[derive(Debug)]
pub struct Sockets;
impl HTTPPoolProvider for Sockets {
    fn connect_stream(
        &self,
        host: String,
        port: u16,
        tls: bool,
        timeout: Option<Duration>,
    ) -> ConnectStream {
        Box::pin(async move {
            let connect = tokio::net::TcpStream::connect((host.as_str(), port));
            let tcp = match timeout {
                Some(t) => tokio::time::timeout(t, connect)
                    .await
                    .map_err(|_| io::ErrorKind::TimedOut)??,
                None => connect.await?,
            };
            let _ = tcp.set_nodelay(true);
            if !tls {
                return Ok(Box::new(tcp) as Box<dyn Duplex>);
            }
            let name = rustls::pki_types::ServerName::try_from(host).map_err(io::Error::other)?;
            let stream = tokio_rustls::TlsConnector::from(websocket_tls_config()?)
                .connect(name, tcp)
                .await?;
            Ok(Box::new(stream) as Box<dyn Duplex>)
        })
    }
    fn pools(
        &self,
        timeout: Option<Duration>,
        count: usize,
    ) -> io::Result<Vec<Arc<dyn HTTPTransport>>> {
        let certificate_file = std::env::var_os("SSL_CERT_FILE");
        let roots = root_certificates(certificate_file.as_deref().map(Path::new))?;
        (0..count)
            .map(|_| pool(roots.clone(), timeout, Matcher::from_env()))
            .collect()
    }
}

pub fn pool(
    roots: rustls::RootCertStore,
    timeout: Option<Duration>,
    proxy: Matcher,
) -> io::Result<Arc<dyn HTTPTransport>> {
    Ok(Arc::new(build_client_with_proxy(roots, timeout, proxy)?))
}

impl std::fmt::Debug for HTTPClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HTTPClient")
    }
}
struct Gate(Arc<dyn PeerCheck>);
impl ConnectionCheck for Gate {
    fn check(&self, connected: &Connected) -> Pin<Box<dyn Future<Output = io::Result<()>> + Send>> {
        let mut extras = http::Extensions::new();
        connected.get_extras(&mut extras);
        match extras.get::<Peer>() {
            Some(peer) => self.0.check(*peer),
            None => Box::pin(async {
                Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "connection omitted peer metadata",
                ))
            }),
        }
    }
}

impl HTTPTransport for HTTPClient {
    fn start(&self, mut request: WireRequest) -> io::Result<Box<dyn HTTPTransfer>> {
        if let Some(check) = request.extensions_mut().remove::<CheckPeer>() {
            request
                .extensions_mut()
                .insert(CheckConnection(Arc::new(Gate(check.0))));
        }
        let capture = CaptureSendStart::default();
        request.extensions_mut().insert(capture.clone());
        let client = self.clone();
        let opening = Box::pin(async move {
            let mut response = client
                .request(request.map(Full::new))
                .await
                .map_err(|e| network_error(&e))?;
            if let Some(start) = *capture.0.lock().expect("send start poisoned") {
                response.extensions_mut().insert(SendStart(start));
            }
            Ok(response)
        });
        Ok(Box::new(Transfer {
            opening: Some(opening),
            body: None,
            pending: Bytes::new(),
        }))
    }
}
type Opening =
    Pin<Box<dyn Future<Output = io::Result<http::Response<hyper::body::Incoming>>> + Send>>;
struct Transfer {
    opening: Option<Opening>,
    body: Option<hyper::body::Incoming>,
    pending: Bytes,
}
impl HTTPTransfer for Transfer {
    fn poll_headers(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<WireResponse>> {
        let opening = self.opening.as_mut().ok_or(io::ErrorKind::InvalidInput)?;
        let response = std::task::ready!(opening.as_mut().poll(cx));
        self.opening = None;
        let (mut head, body) = response?.into_parts();
        // Hyper retains an HTTP/1 reason in ReasonPhrase only when it
        // differs from the canonical text. HTTP/2 has no reason phrase.
        if matches!(head.version, http::Version::HTTP_10 | http::Version::HTTP_11) {
            let reason = match head.extensions.get::<hyper::ext::ReasonPhrase>() {
                Some(text) => text.as_bytes().iter().copied().map(char::from).collect(),
                None => head.status.canonical_reason().unwrap_or_default().to_owned(),
            };
            head.extensions.insert(WireStatusText(reason));
        }
        self.body = Some(body);
        Poll::Ready(Ok(http::Response::from_parts(head, ())))
    }
    fn poll_read(&mut self, cx: &mut Context<'_>, max: usize) -> Poll<io::Result<Option<Bytes>>> {
        if max == 0 {
            return Poll::Ready(Err(io::ErrorKind::InvalidInput.into()));
        }
        let body = self.body.as_mut().ok_or(io::ErrorKind::InvalidInput)?;
        while self.pending.is_empty() {
            let Some(frame) = std::task::ready!(Pin::new(&mut *body).poll_frame(cx)) else {
                return Poll::Ready(Ok(None));
            };
            if let Ok(bytes) = frame.map_err(|e| network_error(&e))?.into_data() {
                self.pending = bytes;
            }
        }
        Poll::Ready(Ok(Some(self.pending.split_to(max.min(self.pending.len())))))
    }
}
