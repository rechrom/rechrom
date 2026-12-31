//! The original ScriptableDocumentParser boundary shared by HTML and XML.
//! Document::CreateParser, document.cc:3653-3685. Each document owns one parser
//! and borrows the same original arena only during pump or synchronous script.
#![allow(non_snake_case)]
use crate::{
    html_parser::{
        HTMLDocumentParser, HTMLDocumentParserState, HTMLParserResult, ParserSynchronizationPolicy,
    },
    preload_scanner::PreloadScanResult,
    HTMLParserHost,
};
use dom::Document;
use std::{io, rc::Rc, time::Duration};

/// Document::CreateParser for a frame's SVG document (document.cc:3661–3685).
/// The selected instance may own state across navigations. A failed creation
/// must leave the document without a parser.
// Kept: Blink XMLDocumentParser / XMLDocumentParserRs selection for SVG.
pub trait IXMLParserEngine {
    fn CreateParser(&self, document: &Document) -> io::Result<Box<dyn ScriptableDocumentParser>>;
}

/// The built-in parser also serves standalone XML documents. A frame uses
/// the entire arena, so its target is always the document root.
impl IXMLParserEngine for XMLParserFactory {
    fn CreateParser(&self, document: &Document) -> io::Result<Box<dyn ScriptableDocumentParser>> {
        Ok(self(document, None))
    }
}

/// Document::CreateParser (document.cc:3653–3685). One selected engine
/// survives frame navigation. Every call creates a fresh document parser.
/// XML is a build capability, also used by DOMParser and detached SVG.
// Kept: Blink Document::CreateParser, implemented by DocumentParserEngine.
pub trait IDocumentParserEngine {
    fn XMLParser(&self) -> Option<&dyn IXMLParserEngine>;
    fn CreateHTMLParser(
        &self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
        policy: ParserSynchronizationPolicy,
    ) -> io::Result<Box<dyn ScriptableDocumentParser>>;
}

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

/// HTMLDocumentParser's speculative scanner. XML has no preload scanner.
// Kept: HTMLDocumentParser::ScanInBackground, implemented by HTMLDocumentParserState.
pub trait ParserPreloadScanner {
    fn EnablePreloadScanning(&mut self, scripting: bool);
    fn DisablePreloadScanning(&mut self);
    fn ScanPreloads(&mut self, budget: usize) -> PreloadScanResult;
}

pub trait ScriptableDocumentParser {
    fn Lifecycle(&self) -> std::rc::Rc<dom::document_parser_lifecycle::DocumentParserLifecycle>;
    fn Detach(&mut self);
    fn StopParsing(&mut self);
    fn SetTextEncoding(&mut self, label: &str) -> io::Result<()>;
    fn AppendBytes(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn FinishBytes(&mut self) -> io::Result<()>;
    fn Append(&mut self, text: &str);
    fn FinishInput(&mut self);
    fn CommitDecodedEncodingData(&self, document: &mut Document);
    fn BufferedInputCharacters(&self) -> usize;
    fn IsPaused(&self) -> bool;
    fn IsFinished(&self) -> bool;
    fn ResumeAfterScript(&mut self);
    fn InsertFromScript(&mut self, text: &str) -> Result<(), dom::error::DOMException>;
    fn PreloadScanner(&mut self) -> Option<&mut dyn ParserPreloadScanner>;
    /// Lend the resident parser for one synchronous script task, including
    /// deferred scripts after EOF. The task cannot retain the document.
    fn RunParserTask(
        &mut self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
        task: &mut dyn FnMut(&mut DocumentParser<'_, '_>) -> io::Result<()>,
    ) -> io::Result<()>;
    fn PumpWithTimeBudget(
        &mut self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
        tokens: usize,
        budget: Duration,
    ) -> io::Result<HTMLParserResult>;
}

/// None targets the frame document. A node index targets a detached
/// document in the same arena without replacing the frame's lifecycle.
pub type XMLParserFactory = fn(&Document, Option<usize>) -> Box<dyn ScriptableDocumentParser>;

pub const XML_PARSER: Option<XMLParserFactory> = match foundation::WEB_MODULES.xml {
    Some(_) => Some(crate::xml_document_parser::CreateParser),
    None => None,
};

pub enum DocumentParser<'p, 'd> {
    HTML(&'p mut HTMLDocumentParser<'d>),
    Scriptable(&'p mut dyn ScriptableDocumentParser, &'p mut Document),
}
impl DocumentParser<'_, '_> {
    pub fn WithDocument<R>(&mut self, task: impl FnOnce(&mut Document) -> R) -> R {
        match self {
            Self::HTML(parser) => parser.WithDocument(task),
            Self::Scriptable(_, document) => task(document),
        }
    }
    pub fn WithPausedDocument<R>(&mut self, task: impl FnOnce(&mut Document) -> R) -> R {
        match self {
            Self::HTML(parser) => parser.WithPausedDocument(task),
            Self::Scriptable(parser, document) => {
                assert!(parser.IsPaused());
                let _script_scope = parser.Lifecycle().EnterExecutingScript();
                task(document)
            }
        }
    }
    pub fn ResumeAfterScript(&mut self) {
        match self {
            Self::HTML(parser) => parser.ResumeAfterScript(),
            Self::Scriptable(parser, _) => parser.ResumeAfterScript(),
        }
    }
    pub fn InsertFromScript(&mut self, text: &str) {
        match self {
            Self::HTML(parser) => parser.InsertFromScript(text),
            Self::Scriptable(parser, _) => {
                if let Err(error) = parser.InsertFromScript(text) {
                    std::panic::panic_any(error);
                }
            }
        }
    }
}

impl ParserPreloadScanner for HTMLDocumentParserState {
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
    fn RunParserTask(
        &mut self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
        task: &mut dyn FnMut(&mut DocumentParser<'_, '_>) -> io::Result<()>,
    ) -> io::Result<()> {
        self.WithParser(document, host, |parser| {
            task(&mut DocumentParser::HTML(parser))
        })
    }
}
