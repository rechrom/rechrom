//! Parser selection and the live script boundary shared by HTML, XML and
//! DocumentLoader. Each parser owns its input and yields the original DOM
//! for the duration of a single synchronous script task.
#![allow(non_snake_case, non_camel_case_types)]

pub mod html_parser_host;
mod markup;
pub use markup::{IDOMParserEngine, IHTMLFragmentParserEngine, IMarkupParserEngine};
mod scanner;
mod script;
pub mod text_decoder;
pub use html_parser_host::{HTMLParserHost, ParserElementEvent, ParserElementPhase};
pub use scanner::{
    DiagnosticCandidate, DiagnosticScanResult, DiagnosticScanner, ParserPreloadScanner,
    PreloadCandidate, PreloadKind, PreloadScanResult,
};
pub use script::DocumentParser;

use dom::Document;
use std::{io, time::Duration};

// cpp: html/html_parser.h:17-22
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum HTMLParserStatus {
    /// Available input is exhausted; Append may supply the next decoded chunk.
    #[default]
    kNeedMoreInput,
    /// Token budget is exhausted; schedule another turn rather than looping.
    kYielded,
    /// Keep the insertion point paused until the caller executes the script.
    kWaitingForScript,
    /// EOF has been processed. This does not imply DOMContentLoaded or load.
    kFinished,
}

// cpp: html/html_parser.h:24-29
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HTMLSourcePosition {
    pub line: u32,
    pub column: u32,
}
impl Default for HTMLSourcePosition {
    fn default() -> Self {
        Self { line: 1, column: 1 }
    }
}

// cpp: html/html_parser.h:31-36
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParserScript {
    pub node_id: u64,
    pub start_position: HTMLSourcePosition,
}

// cpp: html/html_parser.h:38-41
/// ParserSynchronizationPolicy, parser_synchronization_policy.h:12-15;
/// document_loader.cc3519-3523; html_document_parser.cc754-763.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParserSynchronizationPolicy {
    AllowDeferredParsing,
    ForceSynchronousParsing,
}

#[derive(Clone, Debug, Default)]
pub struct HTMLParserResult {
    pub status: HTMLParserStatus,
    pub script: Option<ParserScript>,
}

/// Document::CreateParser for a frame's SVG document (document.cc:3661–3685).
/// The selected instance may own state across navigations. A failed creation
/// must leave the document without a parser.
// Kept: Blink XMLDocumentParser / XMLDocumentParserRs selection for SVG.
pub trait IXMLParserEngine {
    fn CreateParser(&self, document: &Document) -> io::Result<Box<dyn ScriptableDocumentParser>>;
}

/// HTMLDocumentParser::CreateForDocument (html_document_parser.cc:357–393).
/// Each document gets its own parser over its original DOM.
pub trait IHTMLParserEngine {
    fn CreateParser(
        &self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
        policy: ParserSynchronizationPolicy,
    ) -> io::Result<Box<dyn ScriptableDocumentParser>>;
}

/// Document::CreateParser (document.cc:3653–3685). Borrow the selected
/// capability before document initialization, create the parser after
/// commit policy and timing are installed.
pub trait IDocumentParserEngine {
    fn SelectParser(&self, mime_type: &str) -> io::Result<SelectedParser<'_>>;
}

pub enum SelectedParser<'a> {
    HTML(&'a dyn IHTMLParserEngine),
    SVG(&'a dyn IXMLParserEngine),
}

impl SelectedParser<'_> {
    pub fn CreateParser(
        &self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
        policy: ParserSynchronizationPolicy,
    ) -> io::Result<Box<dyn ScriptableDocumentParser>> {
        match self {
            Self::HTML(html) => html.CreateParser(document, host, policy),
            Self::SVG(xml) => xml.CreateParser(document),
        }
    }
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
