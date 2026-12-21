// The request/operation contract is shared with the canonical document
// ResourceFetcher registry. Preserve the original API and Rust type identity.
pub use crate::{
    SharedXMLHttpRequestTransport, XMLHttpRequestData, XMLHttpRequestOperation, XMLHttpRequestTransport,
    XMLHttpResponseData, XMLHttpStreamEvent, XMLHttpStreamOperation,
};
