//! HTMLDocumentParser::RunScriptsForPausedTreeBuilder and
//! IsExecutingScript (html_document_parser.cc:664–684,1146–1150).
use crate::ScriptableDocumentParser;
use dom::Document;

/// One exclusive script turn. A parser may have reached EOF while its
/// deferred scripts still need access to the same document. Neither the
/// tokenizer nor the tree builder needs to be resumed for that access.
pub struct DocumentParser<'p, 'd> {
    parser: &'p mut dyn ScriptableDocumentParser,
    document: &'d mut Document,
}

impl<'p, 'd> DocumentParser<'p, 'd> {
    pub fn new(parser: &'p mut dyn ScriptableDocumentParser, document: &'d mut Document) -> Self {
        // The resident parser verifies arena identity before committing
        // decoder metadata. A script must observe the actual encoding.
        parser.CommitDecodedEncodingData(document);
        Self { parser, document }
    }

    pub fn WithDocument<R>(&mut self, task: impl FnOnce(&mut Document) -> R) -> R {
        task(self.document)
    }

    pub fn WithPausedDocument<R>(&mut self, task: impl FnOnce(&mut Document) -> R) -> R {
        assert!(self.parser.IsPaused(), "parser is not waiting for a script");
        let _script_scope = self.parser.Lifecycle().EnterExecutingScript();
        self.WithDocument(task)
    }

    pub fn ResumeAfterScript(&mut self) {
        self.parser.ResumeAfterScript();
    }

    pub fn InsertFromScript(&mut self, text: &str) {
        if let Err(error) = self.parser.InsertFromScript(text) {
            std::panic::panic_any(error);
        }
    }
}
