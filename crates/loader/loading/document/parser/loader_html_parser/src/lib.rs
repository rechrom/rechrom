//! HTML tokenizer, tree builder and scanners. The document assembly
//! supplies a host and the synchronization policy for each new parser.
#![feature(allocator_api)]
#![allow(non_snake_case, non_upper_case_globals, non_camel_case_types)]

pub mod diagnostic_scanner;
pub mod html_construction_site;
mod html_meta_charset_parser;
pub mod html_parser;
pub mod html_srcset_parser;
pub mod parser_content_policy;
pub mod sizes_attribute_parser;
use loader_html_tokenizer::tags as html_tag_names;

/// The parser's existing public module paths also serve fragment and SVG clients.
pub mod parser {
    pub use crate::{
        html_construction_site, html_srcset_parser, parser_content_policy, sizes_attribute_parser,
    };
    pub use loader_html_tokenizer::{
        entities as html_entity_parser, entity_search as html_entity_search,
        entity_table as html_entity_table, idioms as html_parser_idioms, literal_buffer,
        markup as markup_tokenizer_inlines, options as html_parser_options,
        preprocessor as input_stream_preprocessor, ranges as html_attributes_ranges,
        segmented_string, token as html_token, tokenizer as html_tokenizer,
    };
}
pub mod preload_scanner;
pub use loader_parser_base::{
    html_parser_host, HTMLParserHost, ParserElementEvent, ParserElementPhase,
};

use dom::Document;
use html_parser::HTMLDocumentParserState;
use loader_parser_base::{
    DiagnosticScanner, HTMLParserResult, IHTMLParserEngine, ParserPreloadScanner,
    ParserSynchronizationPolicy, PreloadScanResult, ScriptableDocumentParser,
};
use std::{io, time::Duration};

pub struct HTMLParserEngine;

impl IHTMLParserEngine for HTMLParserEngine {
    fn CreateParser(
        &self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
        policy: ParserSynchronizationPolicy,
    ) -> io::Result<Box<dyn ScriptableDocumentParser>> {
        let mut parser = HTMLDocumentParserState::new(document, host);
        parser.SetSynchronizationPolicy(policy);
        Ok(Box::new(parser))
    }
}

fn html_text_decoder(label: &str) -> io::Result<loader_parser_base::text_decoder::TextDecoder> {
    loader_parser_base::text_decoder::TextDecoder::new_html(label, || {
        let mut meta = html_meta_charset_parser::HTMLMetaCharsetParser::new();
        Box::new(move |input| meta.CheckForMetaCharset(input))
    })
}

impl ParserPreloadScanner for HTMLDocumentParserState {
    fn CreateDiagnosticScanner(
        &self,
        encoding: &str,
        scripting: bool,
    ) -> io::Result<Option<Box<dyn DiagnosticScanner>>> {
        Ok(Some(Box::new(
            diagnostic_scanner::DiagnosticHTMLScanner::new(encoding, scripting)?,
        )))
    }
    fn EnablePreloadScanning(&mut self, scripting: bool) {
        self.EnablePreloadScanning(scripting)
    }
    fn DisablePreloadScanning(&mut self) {
        self.DisablePreloadScanning()
    }
    fn ScanPreloads(&mut self, budget: usize) -> PreloadScanResult {
        self.ScanPreloads(budget)
    }
}

impl ScriptableDocumentParser for HTMLDocumentParserState {
    fn Lifecycle(&self) -> std::rc::Rc<dom::document_parser_lifecycle::DocumentParserLifecycle> {
        self.Lifecycle()
    }
    fn Detach(&mut self) {
        self.Detach()
    }
    fn StopParsing(&mut self) {
        self.StopParsing()
    }
    fn SetTextEncoding(&mut self, label: &str) -> io::Result<()> {
        self.SetTextEncoding(label)
    }
    fn AppendBytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.AppendBytes(bytes)
    }
    fn FinishBytes(&mut self) -> io::Result<()> {
        self.FinishBytes()
    }
    fn Append(&mut self, text: &str) {
        self.Append(text)
    }
    fn FinishInput(&mut self) {
        self.FinishInput()
    }
    fn CommitDecodedEncodingData(&self, document: &mut Document) {
        self.CommitDecodedEncodingData(document)
    }
    fn BufferedInputCharacters(&self) -> usize {
        self.BufferedInputCharacters()
    }
    fn IsPaused(&self) -> bool {
        self.IsPaused()
    }
    fn IsFinished(&self) -> bool {
        self.IsFinished()
    }
    fn ResumeAfterScript(&mut self) {
        self.ResumeAfterScript()
    }
    fn InsertFromScript(&mut self, text: &str) -> Result<(), dom::error::DOMException> {
        self.InsertFromScript(text);
        Ok(())
    }
    fn PreloadScanner(&mut self) -> Option<&mut dyn ParserPreloadScanner> {
        Some(self)
    }
    fn PumpWithTimeBudget(
        &mut self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
        budget: usize,
        time: Duration,
    ) -> io::Result<HTMLParserResult> {
        Ok(self.PumpWithTimeBudget(document, host, budget, time))
    }
}
