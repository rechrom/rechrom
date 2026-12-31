//! Shared HTTP exchange for the host event loop and pooled network executor.
//! The caller supplies a single-hop transport and retains the returned body.
#![allow(non_snake_case, non_upper_case_globals, non_camel_case_types)]

pub mod admission;
mod metadata;
mod policy;
mod response;
pub mod trace;

use url_loader::{
    FetchCredentialsMode, FetchKeepaliveRequestState, FetchMode, FetchOrigin, FetchRedirectMode,
    HTTPRequestData, HTTPRequestPriority, IPAddressSpace, NetworkFetchOptions, RedirectInfo,
    ReferrerPolicy,
};

pub use metadata::SetFetchMetadataHeaders;
pub use policy::{
    fetch_response, protocol_error, send_wire, Exchange, ResponseStart, TransferError, WireStart,
};
pub use response::{
    HTTPRequestOperation, HTTPResponseData, HTTPStreamEvent, HTTPStreamOperation, HTTPWakeCallback,
};

/// Borrow the network context for one redirect chain. Cookies and preflight
/// grants remain shared with other requests made through that context.
pub struct RequestPolicy<'a> {
    pub credentials: bool,
    pub trace_requests: bool,
    pub user_agent: &'a str,
    pub accept_language: &'a str,
    pub user_agent_metadata: Option<&'a weborigin::user_agent_metadata::UserAgentMetadata>,
    pub preflight_cache: &'a cors::PreflightCache,
    pub cookie_store: Option<&'a cookies::CookieMonster>,
}
