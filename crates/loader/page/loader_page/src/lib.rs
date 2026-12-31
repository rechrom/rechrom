//! The Page owns engine selections until startup binds their host services.
mod browser_loader;

pub use browser_loader::BrowserLoader;
use loader_decode::DecodeEngine;
use loader_decode_base::{DecodeServices, IDecodeEngine};
use loader_fetch::ResourceFetcher;
use loader_fetch_base::IResourceFetchEngine;
pub use loader_page_base::{IPageLoaderEngine, PageLoadServices, PageLoading};

/// Return the initial request engine with its own cache and cancellation
/// membership. BrowserLoader binds its document context at startup.
pub fn page_resource_fetch_engine() -> Box<dyn IResourceFetchEngine> {
    Box::new(ResourceFetcher::default())
}

/// Install selected codecs now and leave the open slots to the Page host.
pub fn page_decode_engine(services: DecodeServices) -> Box<dyn IDecodeEngine> {
    Box::new(DecodeEngine::new(services))
}
