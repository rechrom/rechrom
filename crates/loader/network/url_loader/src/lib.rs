//! URL request and response values, fetch policy and operation contracts.
//! A host can supply a URLLoader without the default scheme dispatcher,
//! HTTP runtime, socket implementation or cookie store.
#![allow(non_snake_case)]

pub mod fetch_policy;
mod request;
mod http;
pub use http::{HTTPRequestData, HTTPRequestPriority};
mod local_network_access;
mod stream;
mod loader;

pub use request::{
    FetchCredentialsMode, FetchKeepaliveMetrics, FetchKeepaliveMetricsSnapshot,
    FetchKeepaliveRequestState, FetchMode, FetchOrigin, FetchRedirectMode, NetworkFetchOptions,
    PreflightCacheMode,
};
pub use stream::{
    BufferedURLStream, URLLoadEvent, URLResponseHead, URLStreamOperation, URLWakeCallback,
};
pub use loader::{
    RedirectInfo, RequestDefer, RequestDestination, ResourceLoadPriority, ScriptType,
    URLLoadOperation, URLLoader, URLRequest, URLResponse,
};
pub use weborigin::network_address_space::IPAddressSpace;
pub use weborigin::referrer_policy::{IsSameOrigin, ReferrerPolicy};
