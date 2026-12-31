//! Bind a Page's parser selection to a fresh loader for each LocalFrame.
use super::{FrameLoader, IFrameAttachmentEngine, IFrameLoaderEngine, LocalFrameClient};
use dom::DOM;
use loader_document::document_loader_with_parser;
use loader_document_base::IDocumentLoaderEngine;
use loader_document_parser::{DocumentParserEngine, IDocumentParserEngine};
use loader_fetch_base::IResourceFetchEngine;
use std::{cell::RefCell, rc::Rc};

use loader_engine::loader_engine_with_document;
use loader_engine_base::ILoaderEngine;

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
