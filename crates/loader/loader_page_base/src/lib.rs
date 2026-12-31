//! The embedding selects one loader for the Page. The selected services
//! outlive document replacement. Frame attachment also runs for children.
use dom::DOM;
use loader_decode_base::{DecodeServices, IDecodeEngine};
use loader_fetch_base::{IResourceFetchEngine, ResourceFetchContext};
use loader_frame_base::{IFrameLoaderEngine, LocalFrameClient};
use loader_network_base::URLLoader;
use std::{cell::RefCell, rc::Rc};

/// The Page selects transport, builds a shared decoder, initializes the
/// first fetch context, then attaches the main frame. Child frames reuse
/// the services through the selected fetcher's ForDocument.
// Kept: embedding service for Page loading, default impl in loader.
pub trait IPageLoaderEngine {
    /// None asks the browser context for its configured network transport.
    fn transport(self: Rc<Self>) -> Option<Rc<RefCell<dyn URLLoader>>> {
        None
    }

    fn decoder(&self, services: DecodeServices) -> Rc<dyn IDecodeEngine>;
    fn fetcher(&self, context: ResourceFetchContext) -> Rc<dyn IResourceFetchEngine>;
    fn attach(
        &self,
        fetcher: Rc<dyn IResourceFetchEngine>,
        owner: Rc<RefCell<DOM>>,
        client: Rc<dyn LocalFrameClient>,
    ) -> Rc<dyn IFrameLoaderEngine>;
}
