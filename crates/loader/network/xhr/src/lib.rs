//! Adapt data URLs and the selected network context to script requests.
#![allow(non_snake_case)]

pub mod data;
pub mod http;
pub use data::*;
pub use http::*;
pub use xhr_contracts::*;

// Preserve the module paths exported through loader::fetch::xhr_transport.
pub use data as data_url_xml_http_request;
pub use http as http_xml_http_request;
pub use xhr_contracts as xml_http_request_transport;
