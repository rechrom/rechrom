//! Resident DOM/CSSOM ownership and typed document mutations.
//!
//! Pass the loader's arena and the selected services to [DocumentEngine::new].
//! Use [DocumentEngine::default] for an empty document with the built-in services.
#![allow(non_snake_case)]

mod owner;
mod scroll;
#[cfg(test)]
mod tests;

pub use document_animation::{
    CSSAnimationEventEngine, DocumentAnimationEngine, ICSSAnimationEventEngine,
    IDocumentAnimationEngine,
};
pub use document_contracts as engine;
pub use document_contracts::{
    ConnectedSubtreeRequest, DocumentEffects, DocumentInput, DocumentUpdate, IDocumentEngine,
    DocumentLayoutUpdate, LayoutChanges, PendingScrollUpdate, PendingScrollUpdates, ResourceRequest,
    ScrollInput, ScrollMutation, ScrollUpdate,
};
pub use document_mutations::{
    DOMParserEngine, DocumentMutationEngine, HTMLDocumentParserEngine, HTMLFragmentParserEngine,
    IDOMParserEngine, IDocumentMutationEngine, IHTMLDocumentParserEngine,
    IHTMLFragmentParserEngine, IMarkupParserEngine, IXMLParserEngine, MarkupParserEngine,
    ScriptableDocumentParser, XMLParserEngine,
};
pub use document_scroll::{
    DocumentScrollEngine, IDocumentScrollEngine, IScrollEventEngine, ScrollEventEngine,
};
pub use owner::{DocumentComponents, DocumentEngine};
