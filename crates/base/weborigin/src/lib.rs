#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

//! Blink platform/weborigin and the network / CSP values it is named with.

pub mod content_security_policy;
pub mod network_address_space;
pub mod network_connection_type;
pub mod network_content_type;
pub mod referrer_policy;
mod url_provider;
pub use url_provider::URLProvider;
pub mod security;
pub mod url_escape;
pub mod user_agent_metadata;
