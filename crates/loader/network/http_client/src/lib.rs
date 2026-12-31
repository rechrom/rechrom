//! A network context's HTTP client. The embedding supplies a wire or
//! a native pool. Both use the same redirect, cookie and preflight policy.
#![allow(non_snake_case, non_upper_case_globals)]

mod admission;
mod client;
mod get;
mod host;
mod metadata;
pub mod options;
mod policy;
mod trace;
pub mod websocket;

#[cfg(not(target_family = "wasm"))]
mod local;
#[cfg(not(target_family = "wasm"))]
pub mod request;
#[cfg(not(target_family = "wasm"))]
mod stream;

pub use client::*;
pub use get::{Get, GetResponse, Response};
pub use metadata::SetFetchMetadataHeaders;
pub use options::{HTTPTransportOptions, PRODUCT_MAJOR_VERSION, PRODUCT_VERSION};
pub use url_loader::{
    FetchCredentialsMode, FetchKeepaliveMetrics, FetchKeepaliveMetricsSnapshot,
    FetchKeepaliveRequestState, FetchMode, FetchOrigin, FetchRedirectMode, IPAddressSpace,
    IsSameOrigin, NetworkFetchOptions, ReferrerPolicy,
};

// The embedding may still import these through the original HTTP module paths.
pub use options as http_transport_options;
#[cfg(not(target_family = "wasm"))]
pub use request as http_request;
#[cfg(target_family = "wasm")]
pub mod http_request {
    pub use super::client::{
        HTTPRequestData, HTTPRequestOperation, HTTPRequestPriority, HTTPRequestTransport,
        HTTPResponseData, RedirectInfo, StartHTTPRequest,
    };
}

impl Default for NetworkTransport {
    fn default() -> Self {
        Self::offline()
    }
}
