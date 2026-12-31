//! Parser family assembly and standalone DOM entry points.
#![allow(non_snake_case, non_upper_case_globals)]

pub use document_parser;
pub use dom_parser;
pub use dom_parser::{
    DOMParserEngine, HTMLDocumentParserEngine, IHTMLDocumentParserEngine, IXMLParserEngine,
    ScriptableDocumentParser, XMLParserEngine,
};
pub use html::HTMLFragmentParserEngine;
pub mod link_style;
pub mod markup_fragment;
mod markup;
pub use markup::MarkupParserEngine;

pub use html::{
    diagnostics as diagnostic_scanner, document as html_parser, parser, preload as preload_scanner,
};
pub use parser_contracts::{
    html_parser_host, text_decoder::DecodeTextResource, HTMLParserHost, IDOMParserEngine,
    IHTMLFragmentParserEngine, IMarkupParserEngine, ParserElementEvent, ParserElementPhase,
};
pub use document_parser::xml_document_parser;
