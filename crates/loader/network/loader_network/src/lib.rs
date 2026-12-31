//! URL-based byte loading for HTTP(S), file:, data: and registered memory: URLs.
//! Document parsing, resource scheduling and render blocking belong upstream.

// Chromium identifiers keep their source spelling.
#![allow(non_snake_case)]

pub use loader_cookies as cookies;
pub mod cors;
pub use loader_network_base::fetch_policy;
pub use loader_net_filename as net_filename;
pub mod http_transport;
/// services/network/websocket.cc over net/websockets: the WebSocket client.
pub mod websocket;
pub mod xhr_transport;

mod data;
mod default_url_loader;
mod file;
mod http;
mod memory;
mod metadata;
mod ready;
mod network_utils;
mod sec_header_helpers;

pub use data::{BuildDataURLResponse, DataURLResponse, DecodeStaticDataURL};
pub use default_url_loader::{DefaultURLLoader, DefaultURLLoaderOptions};
pub use crate::http_transport::{IsSameOrigin, ReferrerPolicy};
pub use loader_network_base::{
    RequestDefer, RequestDestination, ResourceLoadPriority, ScriptType, URLLoadOperation,
    URLLoader, URLRequest, URLResponse,
};

pub use loader_network_base::{URLLoadEvent, URLResponseHead, URLStreamOperation, URLWakeCallback};

mod file_stream;

pub use crate::http_transport::{
    FetchCredentialsMode, FetchKeepaliveMetrics, FetchKeepaliveMetricsSnapshot,
    FetchKeepaliveRequestState, FetchMode, FetchOrigin, FetchRedirectMode, NetworkFetchOptions,
};

pub use crate::http_transport::{IPAddressSpace, RedirectInfo};
pub use crate::http_transport::http_transport_options::{PRODUCT_MAJOR_VERSION, PRODUCT_VERSION};
