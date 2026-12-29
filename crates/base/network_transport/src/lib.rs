//! One HTTP exchange. No document, browser profile or request scheduling.
//! A pool may be shared by concurrent requests. Dropping a transfer cancels it.
use std::{
    future::Future,
    io,
    net::SocketAddr,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant},
};

/// A host supplies one HTTP exchange at a time. These types carry no profile,
/// document, priority queue, cookie store or Fetch policy.
pub type WireBytes = bytes::Bytes;
pub type WireHeaderName = http::header::HeaderName;
pub type WireRequest = http::Request<bytes::Bytes>;
pub type WireResponse = http::Response<()>;

/// Optional WireResponse extension for the status line's reason phrase,
/// decoded as a byte string. Protocols without a phrase leave it absent.
#[derive(Clone, Debug)]
pub struct WireStatusText(pub String);

pub trait HTTPTransport: std::fmt::Debug + Send + Sync {
    fn start(&self, request: WireRequest) -> io::Result<Box<dyn HTTPTransfer>>;
}

/// Dropping a transfer cancels it. Only read when polled, return at most the
/// requested number of bytes, and wake the consumer on progress.
pub trait HTTPTransfer: Send {
    fn poll_headers(
        &mut self,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<WireResponse>>;
    fn poll_read(
        &mut self,
        cx: &mut std::task::Context<'_>,
        max: usize,
    ) -> std::task::Poll<io::Result<Option<WireBytes>>>;
}

pub trait Duplex: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> Duplex for T {}
pub type ConnectStream = Pin<Box<dyn Future<Output = io::Result<Box<dyn Duplex>>> + Send>>;

/// Independent connection pools. The caller decides which requests use each pool.
pub trait HTTPPoolProvider: std::fmt::Debug + Send + Sync {
    /// Open a byte stream for a WebSocket handshake. URL and handshake
    /// policy stay with the network service.
    fn connect_stream(
        &self,
        _host: String,
        _port: u16,
        _tls: bool,
        _timeout: Option<Duration>,
    ) -> ConnectStream {
        Box::pin(async { Err(io::ErrorKind::Unsupported.into()) })
    }
    fn pools(
        &self,
        timeout: Option<Duration>,
        count: usize,
    ) -> io::Result<Vec<Arc<dyn HTTPTransport>>>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Direct,
    Proxied,
}

/// Obtained after DNS and pool selection, including on a reused connection.
#[derive(Clone, Copy, Debug)]
pub struct Peer {
    pub transport: Route,
    pub peer: SocketAddr,
}

pub trait PeerCheck: Send + Sync {
    fn check(&self, peer: Peer) -> Pin<Box<dyn Future<Output = io::Result<()>> + Send>>;
}

/// When present on a request, complete this check before sending any bytes.
#[derive(Clone)]
pub struct CheckPeer(pub Arc<dyn PeerCheck>);

/// Recorded on the selected connection, not when a task entered the queue.
#[derive(Clone, Copy)]
pub struct SendStart(pub Instant);

/// An interrupted transfer can be retried only if the caller's method and
/// retry budget allow it. Certificate and permission errors never qualify.
#[derive(Debug)]
pub struct TransientFailure(pub String);
impl std::fmt::Display for TransientFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for TransientFailure {}
pub fn is_transient(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|e| e.is::<TransientFailure>())
}
