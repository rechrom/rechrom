//! Parser family assembly and standalone DOM entry points.
#![allow(non_snake_case, non_upper_case_globals)]

pub use document_parser;
pub mod dom_parser;
pub mod link_style;
pub mod markup_fragment;
pub use markup_fragment::{IMarkupParserEngine, MarkupParserEngine};

pub use html::{
    diagnostics as diagnostic_scanner, document as html_parser, parser, preload as preload_scanner,
};
pub use parser_contracts::{
    html_parser_host, text_decoder::DecodeTextResource, HTMLParserHost, ParserElementEvent,
    ParserElementPhase,
};
pub use xml_parser as xml_document_parser;
