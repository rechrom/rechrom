//! The parser reports source candidates. The receiving document owns
//! request admission and keeps diagnostic observations separate.
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreloadKind {
    Image,
    StyleSheet,
    Script,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreloadCandidate {
    pub kind: PreloadKind,
    /// Native decoded attributes, with the first duplicate winning.
    pub attributes: Vec<(String, String)>,
    /// Ordered direct-child <source> attributes of the current <picture>.
    pub picture_sources: Vec<Vec<(String, String)>>,
    /// Earlier <base href> spellings in document order. The resource owner
    /// resolves them against the document URL, applies base-uri policy, and
    /// chooses the first valid non-data/non-javascript URL. Keeping invalid
    /// spellings here avoids incorrectly making an invalid first base win.
    pub base_hrefs: Vec<String>,
    /// Last valid meta referrer policy, normalized including legacy keywords.
    pub referrer_policy: Option<String>,
    /// End offset in this scanner's decoded UTF-16 input, excluding EOF.
    pub source_utf16_end: usize,
    pub from_insertion: bool,
}

#[derive(Debug, Default)]
pub struct PreloadScanResult {
    pub candidates: Vec<PreloadCandidate>,
    pub work_pending: bool,
    pub finished: bool,
    pub stopped_for_csp: bool,
}

/// An image spelling observed in source, never permission to fetch it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagnosticCandidate {
    /// Native-tokenizer attribute value, including entity decoding, without
    /// trimming or URL resolution. Values over 2048 UTF-8 bytes are omitted.
    pub raw_src: String,
    /// Cumulative decoded source UTF-16 units consumed through this token.
    /// This is neither a byte offset nor an offset in normalized token text.
    pub consumed_utf16: usize,
    /// Lexical base/referrer/CSP boundaries, not an accepted policy version.
    pub policy_epoch: usize,
    pub has_base: bool,
    pub in_picture: bool,
}

#[derive(Debug, Default)]
pub struct DiagnosticScanResult {
    pub observations: Vec<DiagnosticCandidate>,
    /// Cumulative decoded source consumption, excluding the synthetic EOF.
    pub consumed_utf16: usize,
    /// Cumulative source bytes fed to the decoder, including any BOM.
    pub bytes_fed: usize,
    /// The native tokenizer has emitted EOF, not merely received final bytes.
    pub finished: bool,
    /// More scanning may run without additional bytes. False after the native
    /// tokenizer asks for more input, even if an incomplete entity remains.
    pub work_pending: bool,
}

/// A bounded, observational scan over the original response bytes.
pub trait DiagnosticScanner {
    fn AppendBytes(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn FinishBytes(&mut self) -> io::Result<()>;
    fn Scan(&mut self, token_budget: usize) -> DiagnosticScanResult;
}

/// HTMLDocumentParser's speculative scanner. XML has no preload scanner.
// Kept: HTMLDocumentParser::ScanInBackground, implemented by HTMLDocumentParserState.
pub trait ParserPreloadScanner {
    /// A fresh tokenizer for the optional read-ahead trace. The loader
    /// owns the response queue and discards this scanner on input divergence.
    fn CreateDiagnosticScanner(
        &self,
        encoding: &str,
        scripting: bool,
    ) -> io::Result<Option<Box<dyn DiagnosticScanner>>>;
    fn EnablePreloadScanning(&mut self, scripting: bool);
    fn DisablePreloadScanning(&mut self);
    fn ScanPreloads(&mut self, budget: usize) -> PreloadScanResult;
}
