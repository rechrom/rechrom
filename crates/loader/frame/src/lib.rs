//! One navigation loop and client per LocalFrame.
#![allow(non_snake_case)]

mod javascript_url;
mod loader;
mod navigation;

pub use frame_contracts::{
    ChildFrameDocumentRequest, FrameLoaderQuery, IFrameLoaderEngine,
    LocalFrameClient, ProvisionalFrameOwner, ProvisionalNavigation,
};
pub use load_loop::loader_engine_with_document;
pub use javascript_url::{DecodeJavaScriptURL, DecodedJavaScriptURL};
pub use loader::{AboutDocumentSource, FrameLoader};
pub use loader_contracts::{FrameLoaderQueries, ILoaderEngine};
pub use navigation::{
    ChildFrameNavigation, HistoryItemRequest, RestoreChildFrameNavigation, RestoreHistoryRequest,
};

use document_loader::document_loader_with_parser;
use document_state::IDocumentLoaderEngine;
use document_parser::DocumentParserEngine;
use resources::IResourceFetchEngine;
use std::rc::Rc;

/// Frame assembly selects the built-in HTML and optional XML parser once.
/// The implementation receives the same explicit parser argument as an embedder.
pub fn default_document_loader_engine(
    resources: Rc<dyn IResourceFetchEngine>,
) -> Box<dyn IDocumentLoaderEngine> {
    document_loader_with_parser(resources, Rc::new(DocumentParserEngine::default()))
}

/// The same instance used by FrameLoader::Init, available to decorators
/// without exposing the concrete navigation state to the browser.
pub fn default_loader_engine(fetcher: Rc<dyn IResourceFetchEngine>) -> Box<dyn ILoaderEngine> {
    loader_engine_with_document(default_document_loader_engine(fetcher))
}
