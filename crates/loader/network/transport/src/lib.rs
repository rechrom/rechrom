//! URL-based byte loading for HTTP(S), file:, data: and registered memory: URLs.
//! Document parsing, resource scheduling and render blocking belong upstream.

// Chromium identifiers keep their source spelling.
#![allow(non_snake_case)]

mod accept;
mod blob_url_loader;
mod dispatcher;
mod http;
mod memory;
mod metadata;
mod ready;

pub use blob_url_loader::{BlobURLData, BlobURLLoaderFactory};
pub use cookies;
pub use cors;
pub use data_url::{BuildDataURLResponse, DataURLResponse, DecodeStaticDataURL};
pub use filename as net_filename;
pub use http_client as http_transport;
pub use http_client::websocket;
pub use url_loader::fetch_policy;
pub use xhr as xhr_transport;

pub use dispatcher::{DefaultURLLoader, DefaultURLLoaderOptions};
pub use http_client::{IsSameOrigin, ReferrerPolicy};
pub use url_loader::{
    RequestDefer, RequestDestination, ResourceLoadPriority, ScriptType, URLLoadOperation,
    URLLoader, URLRequest, URLResponse,
};

pub use url_loader::{URLLoadEvent, URLResponseHead, URLStreamOperation, URLWakeCallback};

pub use http_client::{
    FetchCredentialsMode, FetchKeepaliveMetrics, FetchKeepaliveMetricsSnapshot,
    FetchKeepaliveRequestState, FetchMode, FetchOrigin, FetchRedirectMode, NetworkFetchOptions,
};

pub use http_client::{IPAddressSpace, RedirectInfo};
pub use http_client::{PRODUCT_MAJOR_VERSION, PRODUCT_VERSION};
