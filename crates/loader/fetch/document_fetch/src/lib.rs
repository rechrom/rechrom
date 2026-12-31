//! Document-side inputs and clients for subresource loading.
//! Only request values and reporting queues cross into the network.
#![allow(non_snake_case)]

mod context;
pub mod font;
mod imports;
mod urls;

pub use context::{
    DocumentRequestOrigin, FetchClientSettings, FetchContext, FrameFetchSecurity,
    FrameFetchSecurityForChildFrame, RawResourceFetchOptions,
};
pub use urls::{RebaseCSSURLs, ResolveCSSURLs, ResolveURLUTF16, ResolveUrl};

pub fn ParseImportMap(
    source: &[u8],
) -> Result<std::collections::HashMap<Vec<u8>, Vec<u8>>, &'static str> {
    imports::JSONCursor::new(source).ParseImportMap()
}
pub fn ResolveModuleReference(base: &[u8], reference: &[u8]) -> Vec<u8> {
    imports::ResolveReferenceBytes(base, reference)
}
