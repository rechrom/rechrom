//! Native socket provider. The kernel owns the transport interfaces.
#![cfg(not(target_family = "wasm"))]
pub mod native;
mod proxy_connector;
pub use native::Sockets;
