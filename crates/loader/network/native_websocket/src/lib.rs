//! The network side of a WebSocket (services/network/websocket.cc over
//! net/websockets at 6c1d401f): the opening handshake of RFC 6455 4.1
//! (websocket_basic_handshake_stream.cc: the request headers, the response
//! validation of ValidateUpgradeResponse / ValidateSubProtocol /
//! ValidateExtensions and the Sec-WebSocket-Accept check), then the framing
//! of websocket_basic_stream.cc and websocket_frame.cc (client masking,
//! fragment reassembly, control frames) and the closing handshake of
//! websocket_channel.cc (echoing a server close, the closing handshake
//! timeout, abnormal closure).
//!
//! The connection runs on the network executor; the renderer side drives a
//! [`WebSocketChannel`] handle: it posts the messages to send and polls the
//! network events, as WebSocketChannelImpl talks to the network service's
//! WebSocket over mojo. Each event is queued and the handle's wake callback
//! is called (on the network thread), as each mojo message arrives on the
//! renderer's networking task runner.
//!
//! Not translated: permessage-deflate (no extension is offered), proxies
//! (the connection is direct), HTTP/2 WebSockets (RFC 8441), the handshake's
//! HTTP authentication and redirects (any status but 101 fails), the
//! throttling of failed connections per IP (WebSocketEndpointLockManager).

#![cfg(not(target_family = "wasm"))]
#![allow(non_snake_case, non_upper_case_globals)]

mod connection;

use network_transport::HTTPPoolProvider;
use std::sync::Arc;
use tokio::runtime::Handle;
use websocket::*;

/// Only the settings needed for an opening handshake. The network context
/// owns the cookie store and all connections use that same store.
#[derive(Clone, Debug)]
pub struct HandshakeOptions {
    pub connect_timeout_ms: i64,
    pub user_agent: String,
    pub accept_language: String,
    pub cookie_store: Option<Arc<cookies::CookieMonster>>,
}

#[derive(Debug)]
pub struct NativeWebSockets {
    provider: Arc<dyn HTTPPoolProvider>,
    executor: Handle,
    options: HandshakeOptions,
}

impl NativeWebSockets {
    pub fn new(
        provider: Arc<dyn HTTPPoolProvider>,
        executor: Handle,
        options: HandshakeOptions,
    ) -> Self {
        Self {
            provider,
            executor,
            options,
        }
    }
}
