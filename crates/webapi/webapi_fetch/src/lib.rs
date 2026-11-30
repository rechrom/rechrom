//! WebAPI fetch area: the native bindings of Blink core/fetch,
//! core/xmlhttprequest, core/dom/abort_controller.cc / abort_signal.cc,
//! the Navigation API and History (core/navigation_api, core/frame/history)
//! and Trusted Types (core/trusted_types).
//!
//! Every algorithm and retained state stays in its upstream owner
//! (`interaction`'s AbortSignal / NavigationApi / History, the Document's
//! compiled CSP, the `xhr_transport` loader). This package projects them to
//! Web IDL over the Window's native wrapper store, which the facade lends
//! through [`wrapper_store::FetchBindingsHost`]. Page callbacks cross
//! [`doors`].
//!
//! Generated bindings (`bindings`): AbortController / AbortSignal and
//! Trusted Types are routed; XMLHttpRequest (`xml_http_request::
//! XMLHttpRequestBinding` over the native request state machine) and the
//! Navigation API (`navigation::NavigationBinding`) are prepared, not yet
//! routed by the facade. It never names the `webapi` facade or another `webapi_*`
//! area (crates/webapi/README.md).
#![allow(non_snake_case)]

pub mod abort_signal;
pub mod bindings;
pub mod doors;
pub mod headers;
mod idl;
pub mod navigation;
pub mod script_value;
pub mod trusted_types;
pub mod wrapper_store;
pub mod xml_http_request;
