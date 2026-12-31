//! FrameLoader selects the built-in document engine only for default assembly.
use crate::default_document_loader_engine;
use loader_fetch_base::IResourceFetchEngine;
use std::rc::Rc;

pub use loader_engine::loader_engine_with_document;
pub use loader_engine_base::{FrameLoaderQueries, ILoaderEngine};

/// The same instance used by FrameLoader::Init, available to decorators
/// without exposing the concrete navigation state to the browser.
pub fn default_loader_engine(fetcher: Rc<dyn IResourceFetchEngine>) -> Box<dyn ILoaderEngine> {
    loader_engine_with_document(default_document_loader_engine(fetcher))
}
