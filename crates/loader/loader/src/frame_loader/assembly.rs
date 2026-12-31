//! Bind a Page's parser selection to a fresh loader for each LocalFrame.
use super::{FrameLoader, IFrameAttachmentEngine, IFrameLoaderEngine, LocalFrameClient};
use crate::{default_document_loader_engine, document_loader_with_parser};
use dom::DOM;
use html_parser::document_parser::{DocumentParserEngine, IDocumentParserEngine};
use loader_fetch_base::IResourceFetchEngine;
use std::{cell::RefCell, rc::Rc};

pub use loader_engine::loader_engine_with_document;
pub use loader_engine_base::{FrameLoaderQueries, ILoaderEngine};

/// The same instance used by FrameLoader::Init, available to decorators
/// without exposing the concrete navigation state to the browser.
pub fn default_loader_engine(fetcher: Rc<dyn IResourceFetchEngine>) -> Box<dyn ILoaderEngine> {
    loader_engine_with_document(default_document_loader_engine(fetcher))
}

/// Share only parser selection. FrameLoader owns navigation state and
/// DocumentLoader creates fresh parser state on each commit.
pub struct FrameAttachmentEngine {
    parser: Rc<dyn IDocumentParserEngine>,
}

impl FrameAttachmentEngine {
    pub fn new(parser: Rc<dyn IDocumentParserEngine>) -> Self {
        Self { parser }
    }
}

impl Default for FrameAttachmentEngine {
    fn default() -> Self {
        Self::new(Rc::new(DocumentParserEngine::default()))
    }
}

impl IFrameAttachmentEngine for FrameAttachmentEngine {
    fn attach(
        &self,
        fetcher: Rc<dyn IResourceFetchEngine>,
        owner: Rc<RefCell<DOM>>,
        client: Rc<dyn LocalFrameClient>,
    ) -> Rc<dyn IFrameLoaderEngine> {
        let document = document_loader_with_parser(fetcher, self.parser.clone());
        FrameLoader::new(loader_engine_with_document(document), owner, client)
    }
}
