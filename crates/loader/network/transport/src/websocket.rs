//! Select the network context's WebSocket service independently of HTTP.
use crate::http_transport::HTTPTransportOptions;
pub use ::websocket::*;
use std::{io, sync::Arc};

/// Both variants retain the service supplied by the embedding. Only the
/// native provider receives the network context's cookies and HTTP settings.
#[derive(Clone, Debug)]
pub(crate) enum Sockets {
    Host(Arc<dyn WebSocketTransport>),
    #[cfg(not(target_family = "wasm"))]
    Pooled(Arc<dyn network_transport::HTTPPoolProvider>),
}

impl Sockets {
    fn bind(&self, _options: &HTTPTransportOptions) -> io::Result<Arc<dyn WebSocketTransport>> {
        match self {
            Self::Host(service) => Ok(service.clone()),
            #[cfg(not(target_family = "wasm"))]
            Self::Pooled(provider) => {
                let runtime = crate::http_transport::http_request::runtime()?;
                Ok(Arc::new(native_websocket::NativeWebSockets::new(
                    provider.clone(),
                    runtime.handle().clone(),
                    native_websocket::HandshakeOptions {
                        connect_timeout_ms: _options.connect_timeout_ms,
                        user_agent: _options.user_agent.clone(),
                        accept_language: _options.accept_language.clone(),
                        cookie_store: _options.cookie_store.clone(),
                    },
                )))
            }
        }
    }
}

pub(crate) fn bind(
    options: &HTTPTransportOptions,
) -> io::Result<Option<Arc<dyn WebSocketTransport>>> {
    options
        .backend
        .sockets
        .as_ref()
        .map(|s| s.bind(options))
        .transpose()
}

pub(crate) fn open(
    service: Option<&dyn WebSocketTransport>,
    request: WebSocketRequest,
) -> io::Result<WebSocketChannel> {
    WebSocketChannel::connect(service.ok_or(io::ErrorKind::Unsupported)?, request)
}

pub fn StartWebSocket(
    request: WebSocketRequest,
    options: &HTTPTransportOptions,
) -> io::Result<WebSocketChannel> {
    open(bind(options)?.as_deref(), request)
}
