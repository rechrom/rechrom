// Chromium identifiers keep their source spelling.
#![allow(non_snake_case, non_upper_case_globals)]

#[cfg(not(target_family = "wasm"))]
pub mod http_request;
// Standalone loaders can always handle file:, data: and memory: URLs.
// HTTP requires an explicit transport from the embedding.
impl Default for NetworkTransport {
    fn default() -> Self {
        Self::offline()
    }
}
#[cfg(target_family = "wasm")]
pub mod http_request {
    pub use super::transport::{
        HTTPRequestData, HTTPRequestOperation, HTTPRequestPriority, HTTPRequestTransport,
        HTTPResponseData, RedirectInfo, StartHTTPRequest,
    };
}
pub mod http_transport_options;
#[cfg(not(target_family = "wasm"))]
mod local_network_access;

pub use weborigin::network_address_space::IPAddressSpace;
mod admission;
mod host;
mod policy;
mod referrer_policy;
mod request_trace;
mod static_get;
pub use referrer_policy::{IsSameOrigin, ReferrerPolicy};

mod transport;
pub use http_transport_options::HTTPTransportOptions;
pub use static_get::{Get, GetResponse, Response};
pub use transport::*;

#[cfg(not(target_family = "wasm"))]
mod http_stream;

mod fetch_request;
pub use fetch_request::{
    FetchCredentialsMode, FetchKeepaliveMetrics, FetchKeepaliveMetricsSnapshot,
    FetchKeepaliveRequestState, FetchMode, FetchOrigin, FetchRedirectMode, NetworkFetchOptions,
};
