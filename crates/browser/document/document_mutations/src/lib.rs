//! DOM and stylesheet changes against the active or parser-lent document.
#![allow(non_snake_case)]

use cssom::CSSStyleSheet;
use dom::{
    document_mutation::{self, DocumentEffects},
    dom_mutation::{DOMMutation, DOMMutationError},
    node_removal_observer::MutationFocusTurn,
    Document, DOM,
};
use std::{cell::RefCell, rc::Rc};

pub use html_parser::{
    DOMParserEngine, HTMLDocumentParserEngine, HTMLFragmentParserEngine, IDOMParserEngine,
    IHTMLDocumentParserEngine, IHTMLFragmentParserEngine, IMarkupParserEngine, IXMLParserEngine,
    MarkupParserEngine, ScriptableDocumentParser, XMLParserEngine,
};

// Kept: embedders select the document mutation service for each Page.
pub trait IDocumentMutationEngine {
    /// Run focus removal in the caller's script turn. The DOM transaction
    /// owns the individual borrows and rechecks the target after reentry.
    fn Apply(
        &self,
        owner: &Rc<RefCell<DOM>>,
        mutation: &DOMMutation,
        turn: Option<&mut dyn MutationFocusTurn>,
    ) -> Result<DocumentEffects, DOMMutationError>;

    /// The parser may already hold the only mutable arena borrow.
    fn AppendStyleSheet(&self, document: &mut Document, sheet: CSSStyleSheet) -> DocumentEffects;
}

pub struct DocumentMutationEngine {
    parser: Box<dyn IMarkupParserEngine>,
}

impl DocumentMutationEngine {
    pub fn new(parser: Box<dyn IMarkupParserEngine>) -> Self {
        Self { parser }
    }
}

impl Default for DocumentMutationEngine {
    fn default() -> Self {
        Self::new(Box::new(MarkupParserEngine::default()))
    }
}

impl IDocumentMutationEngine for DocumentMutationEngine {
    fn Apply(
        &self,
        owner: &Rc<RefCell<DOM>>,
        mutation: &DOMMutation,
        turn: Option<&mut dyn MutationFocusTurn>,
    ) -> Result<DocumentEffects, DOMMutationError> {
        // Element::SetInnerHTMLInternal (element.cc:9654-9690). The DOM
        // chooses when parsing is needed and commits only a successful result.
        document_mutation::ApplyDOMMutationInTurn(
            owner,
            mutation,
            |document, request| self.parser.Parse(document, request),
            turn,
        )
    }

    fn AppendStyleSheet(&self, document: &mut Document, sheet: CSSStyleSheet) -> DocumentEffects {
        // StyleEngine::SetNeedsActiveStyleUpdate (style_engine.cc:440-459).
        document_mutation::AppendStyleSheetTo(document, sheet)
    }
}
