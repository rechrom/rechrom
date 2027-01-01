//! The Page owns engine selections until startup binds their host services.
mod browser;

pub use browser::BrowserLoader;
use decode_contracts::{DecodeServices, IDecodeEngine};
use decoder::DecodeEngine;
use fetcher::ResourceFetcher;
pub use page_contracts::{IPageLoaderEngine, PageLoadServices, PageLoading};
use resources::IResourceFetchEngine;

/// Return the initial request engine with its own cache and cancellation
/// membership. BrowserLoader binds its document context at startup.
pub fn page_resource_fetch_engine() -> Box<dyn IResourceFetchEngine> {
    Box::new(ResourceFetcher::default())
}

/// Install selected codecs now and leave the open slots to the Page host.
pub fn page_decode_engine(services: DecodeServices) -> Box<dyn IDecodeEngine> {
    Box::new(DecodeEngine::new(services))
}
