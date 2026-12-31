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
//! routed by the facade. Wave B3 (`body_bindings`, routed):
//! Blob / File (`blob`, core/fileapi), URL / URLSearchParams (`dom_url`,
//! core/url and url_file_api), FormData (`form_data`,
//! core/html/forms/form_data; here because the BodyInit unions brand-test
//! it), Request / Response with the Body mixin and body extraction
//! (`request`, `response`, `body`), their promises (`promise`) and fetch()
//! (`global_fetch`); core/streams' ReadableStream, its default controller
//! and reader and the queuing strategies (`streams`, here because
//! Response.body is a ReadableStream). core/workers' dedicated workers
//! (`workers`) live here too: the Worker object is a messaging endpoint
//! over this area's structured clone, MessageEvent / ErrorEvent and Window
//! wrapper store, and its worker thread runs this area's fetch() transport.
//! core/url_pattern's URLPattern (`url_pattern`, over the `liburlpattern`
//! base root) lives beside URL, whose URL record and canonicalization it
//! shares, for the Window and the worker realm.
//! modules/clipboard's ClipboardItem (`clipboard_item`) lives beside Blob,
//! whose brand its ClipboardItemData union checks.
//! It never names the `webapi` facade or another `webapi_*`
//! area (crates/script/webapi/README.md).
#![allow(non_snake_case)]

pub mod abort_context;
pub mod abort_signal;
pub mod beacon;
pub mod bindings;
pub mod blob;
pub mod broadcast_channel;
pub mod body;
pub mod clipboard_item;
pub mod body_bindings;
#[cfg(rechrom_stream_pipes)]
pub mod compression;
#[cfg(rechrom_stream_pipes)]
pub mod compression_streams;
pub mod doors;
pub mod dom_url;
pub mod encoding;
pub mod file_reader;
#[cfg(rechrom_stream_pipes)]
pub mod encoding_streams;
pub mod event_source;
pub mod network_channels;
pub mod websocket;
pub mod form_data;
pub mod form_data_event;
pub mod generated_calls;
pub mod global_fetch;
pub mod headers;
pub mod locks;
pub mod messaging;
mod idl;
pub mod navigation;
pub mod permissions;
pub mod promise;
mod readable_stream_bytes_consumer;
pub mod request;
pub mod response;
pub mod scheduler;
mod script_tasks;
pub mod script_value;
pub mod storage_manager;
pub mod streams;
pub mod window_supplements;
pub mod trusted_types;
pub mod url_pattern;
pub mod window_fetch;
pub mod workers;
pub mod wrapper_store;
pub mod xml_http_request;
