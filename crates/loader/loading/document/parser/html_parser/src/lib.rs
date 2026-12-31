//! Parser family assembly and standalone DOM entry points.
#![allow(non_snake_case, non_upper_case_globals)]

pub use loader_document_parser as document_parser;
pub mod dom_parser;
pub mod link_style;
pub mod markup_fragment;

pub use loader_html_parser::{diagnostic_scanner, html_parser, parser, preload_scanner};
pub use loader_parser_base::{
    html_parser_host, text_decoder::DecodeTextResource, HTMLParserHost, ParserElementEvent,
    ParserElementPhase,
};
pub use loader_xml_parser as xml_document_parser;
