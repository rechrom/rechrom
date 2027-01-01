//! The per-frame loading workflow. The selected document engine supplies the
//! first fetch context and owns response delivery and parser state. This
//! engine orders replacement, commit, script turns, resources and completion.
#![allow(non_snake_case)]

mod document;
mod engine;

use document_state::IDocumentLoaderEngine;
use loader_contracts::ILoaderEngine;

pub use document::{
    ChildNavigationDocumentInputs, CreateChildFrameDocument, CreateNavigationDocument,
    FrameCredentialless,
};
pub use engine::LoaderEngine;

/// Retain the ordinary commit, resource and completion protocol with a
/// caller-selected document engine. Its first fetch context is authoritative.
pub fn loader_engine_with_document(
    document: Box<dyn IDocumentLoaderEngine>,
) -> Box<dyn ILoaderEngine> {
    Box::new(LoaderEngine::new(document, None))
}
