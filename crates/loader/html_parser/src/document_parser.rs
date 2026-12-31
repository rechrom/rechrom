//! The original ScriptableDocumentParser boundary shared by HTML and XML.
//! Document::CreateParser, document.cc:3653-3685. Each document owns one parser
//! and borrows the same original arena only during pump or synchronous script.
#![allow(non_snake_case)]
use crate::{
    diagnostic_scanner::{DiagnosticHTMLScanner, DiagnosticScanner},
    html_parser::{HTMLDocumentParserState, HTMLParserResult, ParserSynchronizationPolicy},
    preload_scanner::PreloadScanResult,
    HTMLParserHost,
};
use dom::Document;
pub use loader_parser_base::{
    DocumentParser, IDocumentParserEngine, IXMLParserEngine, ParserPreloadScanner,
    ScriptableDocumentParser, XMLParserFactory,
};
use std::{io, rc::Rc, time::Duration};

pub struct DocumentParserEngine {
    xml: Option<Rc<dyn IXMLParserEngine>>,
}

impl DocumentParserEngine {
    pub fn new(xml: Option<Rc<dyn IXMLParserEngine>>) -> Self {
        Self { xml }
    }
}

impl Default for DocumentParserEngine {
    fn default() -> Self {
        Self::new(XML_PARSER.map(|factory| Rc::new(factory) as Rc<dyn IXMLParserEngine>))
    }
}

impl IDocumentParserEngine for DocumentParserEngine {
    fn XMLParser(&self) -> Option<&dyn IXMLParserEngine> {
        self.xml.as_deref()
    }

    fn CreateHTMLParser(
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

pub const XML_PARSER: Option<XMLParserFactory> = match foundation::WEB_MODULES.xml {
    Some(_) => Some(crate::xml_document_parser::CreateParser),
    None => None,
};

impl ParserPreloadScanner for HTMLDocumentParserState {
    fn CreateDiagnosticScanner(
        &self,
        encoding: &str,
        scripting: bool,
    ) -> io::Result<Option<Box<dyn DiagnosticScanner>>> {
        Ok(Some(Box::new(DiagnosticHTMLScanner::new(
            encoding, scripting,
        )?)))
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
