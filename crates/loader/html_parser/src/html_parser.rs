#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code)]

use dom::persistent_document::{
    CompatibilityMode, DOMAttribute, DOMNamespace, DOMNode, DOMNodeType,
    DeclarativeShadowRootAllowState, PersistentDocument, DOM,
};
use foundation::BlinkString;

use crate::html_parser_host::{HTMLParserHost, ParserElementEvent};
use crate::html_tag_names::LookupHtmlTag;
use crate::parser::html_construction_site::HTMLConstructionSite;
use crate::parser::html_parser_options::HTMLParserOptions;
use crate::parser::html_token::{HTMLToken, TokenType};
use crate::parser::html_tokenizer::HTMLTokenizer;
use crate::parser::literal_buffer::UCharLiteralBuffer;
use crate::parser::parser_content_policy::ParserContentPolicy;
use crate::parser::segmented_string::{PrependType, SegmentedString};
use crate::preload_scanner::{HTMLPreloadScanner, PreloadScanResult};
use dom::error::{invalid_argument, logic_error};
use std::{
    pin::Pin,
    rc::Rc,
    time::{Duration, Instant},
};

/// Main scanner survives parser/script resumes. Script insertion has its own
/// tokenizer/input lifetime and is never appended to the main network scanner.
struct ParserPreloadScanning {
    scripting: bool,
    main: HTMLPreloadScanner,
    insertions: Vec<HTMLPreloadScanner>,
    active_insertion: Option<usize>,
    stopped_for_csp: bool,
}
impl ParserPreloadScanning {
    fn new(scripting: bool, owner: memory_allocator::MemoryAllocator) -> Self {
        Self {
            scripting,
            main: HTMLPreloadScanner::new_in(scripting, false, owner),
            insertions: Vec::new(),
            active_insertion: None,
            stopped_for_csp: false,
        }
    }
    fn Insert(&mut self, text: &BlinkString) {
        if self.stopped_for_csp || text.empty() {
            return;
        }
        let index = match self.active_insertion {
            Some(index) => index,
            None => {
                self.insertions
                    .push(HTMLPreloadScanner::new_in(self.scripting, true, self.main.allocator().clone()));
                let index = self.insertions.len() - 1;
                self.active_insertion = Some(index);
                index
            }
        };
        self.insertions[index].AppendDecoded(text);
    }
    fn EndInsertion(&mut self) {
        if let Some(index) = self.active_insertion.take() {
            self.insertions[index].FinishInput();
        }
    }
    fn Scan(&mut self, token_budget: usize) -> PreloadScanResult {
        if self.stopped_for_csp {
            return PreloadScanResult {
                stopped_for_csp: true,
                ..PreloadScanResult::default()
            };
        }
        let mut result = PreloadScanResult {
            finished: true,
            ..PreloadScanResult::default()
        };
        // Inserted source precedes the next network segment at the parser's
        // insertion point. A CSP meta in a write must stop all future scans,
        // including the main network scanner, until the policy owner can
        // publish an applied checkpoint.
        for scanner in &mut self.insertions {
            let mut insertion = scanner.Scan(token_budget);
            result.candidates.append(&mut insertion.candidates);
            result.work_pending |= insertion.work_pending;
            result.finished &= insertion.finished;
            result.stopped_for_csp |= insertion.stopped_for_csp;
            if result.stopped_for_csp {
                break;
            }
        }
        if !result.stopped_for_csp {
            let mut main = self.main.Scan(token_budget);
            result.candidates.append(&mut main.candidates);
            result.work_pending |= main.work_pending;
            result.finished &= main.finished;
            result.stopped_for_csp = main.stopped_for_csp;
        }
        if result.stopped_for_csp {
            self.stopped_for_csp = true;
            self.insertions.clear();
            self.active_insertion = None;
            result.work_pending = false;
        } else if self.active_insertion.is_none()
            && self
                .insertions
                .iter_mut()
                .all(|scanner| scanner.Scan(0).finished)
        {
            self.insertions.clear();
        }
        result
    }
}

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

// cpp: html/html_parser.cc:23-29
fn IsHTMLWhitespace(text: &str) -> bool {
    for &character in text.as_bytes() {
        if character != b' '
            && character != b'\t'
            && character != b'\n'
            && character != b'\r'
            && character != b'\x0C'
        {
            return false;
        }
    }
    true
}

// cpp: html/html_parser.cc:31-38
fn IsOneOf(name: &str, names: &[&str]) -> bool {
    for &candidate in names {
        if name == candidate {
            return true;
        }
    }
    false
}

// cpp: html/html_parser.cc:40-44
fn IsVoidElement(name: &str) -> bool {
    IsOneOf(
        name,
        &[
            "area", "base", "basefont", "bgsound", "br", "col", "embed", "frame", "hr", "img",
            "input", "keygen", "link", "meta", "param", "source", "track", "wbr",
        ],
    )
}

// cpp: html/html_parser.cc:46-52
fn ClosesParagraph(name: &str) -> bool {
    IsOneOf(
        name,
        &[
            "address",
            "article",
            "aside",
            "blockquote",
            "div",
            "dl",
            "fieldset",
            "footer",
            "form",
            "h1",
            "h2",
            "h3",
            "h4",
            "h5",
            "h6",
            "header",
            "hgroup",
            "hr",
            "main",
            "menu",
            "nav",
            "ol",
            "p",
            "pre",
            "search",
            "section",
            "table",
            "ul",
        ],
    )
}

// cpp: html/html_parser.cc:54-57
fn IsFormattingElement(name: &str) -> bool {
    IsOneOf(
        name,
        &[
            "a", "b", "big", "code", "em", "font", "i", "nobr", "s", "small", "strike", "strong",
            "tt", "u",
        ],
    )
}

// cpp: html/html_parser.cc:59-72
fn IsSpecialElement(name: &str) -> bool {
    IsOneOf(
        name,
        &[
            "address",
            "applet",
            "area",
            "article",
            "aside",
            "base",
            "basefont",
            "bgsound",
            "blockquote",
            "body",
            "br",
            "button",
            "caption",
            "center",
            "col",
            "colgroup",
            "dd",
            "details",
            "dir",
            "div",
            "dl",
            "dt",
            "embed",
            "fieldset",
            "figcaption",
            "figure",
            "footer",
            "form",
            "frame",
            "frameset",
            "h1",
            "h2",
            "h3",
            "h4",
            "h5",
            "h6",
            "head",
            "header",
            "hgroup",
            "hr",
            "html",
            "iframe",
            "img",
            "input",
            "li",
            "link",
            "listing",
            "main",
            "marquee",
            "menu",
            "meta",
            "nav",
            "noembed",
            "noframes",
            "noscript",
            "object",
            "ol",
            "p",
            "param",
            "plaintext",
            "pre",
            "script",
            "search",
            "section",
            "select",
            "source",
            "style",
            "summary",
            "table",
            "tbody",
            "td",
            "template",
            "textarea",
            "tfoot",
            "th",
            "thead",
            "title",
            "tr",
            "track",
            "ul",
            "wbr",
            "xmp",
        ],
    )
}

// cpp: html/html_parser.cc:74-81
fn StartsBlockElement(name: &str) -> bool {
    IsOneOf(
        name,
        &[
            "address",
            "article",
            "aside",
            "blockquote",
            "center",
            "details",
            "dialog",
            "dir",
            "div",
            "dl",
            "fieldset",
            "figcaption",
            "figure",
            "footer",
            "form",
            "h1",
            "h2",
            "h3",
            "h4",
            "h5",
            "h6",
            "header",
            "hgroup",
            "li",
            "listing",
            "main",
            "menu",
            "nav",
            "ol",
            "p",
            "pre",
            "search",
            "section",
            "summary",
            "table",
            "tbody",
            "td",
            "tfoot",
            "th",
            "thead",
            "tr",
            "ul",
        ],
    )
}

// cpp: html/html_parser.cc:83-88
fn LowerASCII(mut value: String) -> String {
    value.make_ascii_lowercase();
    value
}

// cpp: html/html_parser.cc:90-92
fn Attribute<'a>(node: &'a DOMNode, name: &str) -> Option<&'a DOMAttribute> {
    node.FindAttribute(name)
}

// cpp: html/html_parser.cc:94-105
fn IsHTMLIntegrationPoint(node: &DOMNode) -> bool {
    if node.Namespace() == DOMNamespace::kSVG {
        return IsOneOf(
            &LowerASCII(node.Name().to_owned()),
            &["foreignobject", "desc", "title"],
        );
    }
    if node.Namespace() != DOMNamespace::kMathML || node.Name() != "annotation-xml" {
        return false;
    }
    let Some(encoding) = Attribute(node, "encoding") else {
        return false;
    };
    let value = LowerASCII(encoding.value.clone());
    value == "text/html" || value == "application/xhtml+xml"
}

// cpp: html/html_parser.cc:107-110
fn IsMathMLTextIntegrationPoint(node: &DOMNode) -> bool {
    node.Namespace() == DOMNamespace::kMathML
        && IsOneOf(node.Name(), &["mi", "mo", "mn", "ms", "mtext"])
}

// cpp: html/html_parser.cc:112-116
fn ProcessesStartTagAsHTML(current: &DOMNode, name: &str) -> bool {
    if IsHTMLIntegrationPoint(current) {
        return true;
    }
    IsMathMLTextIntegrationPoint(current) && !IsOneOf(name, &["mglyph", "malignmark"])
}

// cpp: html/html_parser.cc:118-134
fn BreaksOutOfForeignContent(token: &HTMLToken, name: &str) -> bool {
    if IsOneOf(
        name,
        &[
            "b",
            "big",
            "blockquote",
            "body",
            "br",
            "center",
            "code",
            "dd",
            "div",
            "dl",
            "dt",
            "em",
            "embed",
            "h1",
            "h2",
            "h3",
            "h4",
            "h5",
            "h6",
            "head",
            "hr",
            "i",
            "img",
            "li",
            "listing",
            "menu",
            "meta",
            "nobr",
            "ol",
            "p",
            "pre",
            "ruby",
            "s",
            "small",
            "span",
            "strong",
            "strike",
            "sub",
            "sup",
            "table",
            "tt",
            "u",
            "ul",
            "var",
        ],
    ) {
        return true;
    }
    if name != "font" {
        return false;
    }
    for attribute in token.Attributes() {
        let attribute_name = attribute.GetName().Utf8();
        if IsOneOf(&attribute_name, &["color", "face", "size"]) {
            return true;
        }
    }
    false
}

// cpp: html/html_parser.cc:136-138
fn BufferToUtf8(buffer: &UCharLiteralBuffer<256>) -> String {
    buffer.AsString().Utf8()
}

// cpp: html/html_parser.cc:140-142
fn IdentifierToUtf8(value: &[u16]) -> String {
    BlinkString::from_utf16(value).Utf8()
}

// cpp: core/html/parser/html_construction_site.cc
// HTMLConstructionSite::SetCompatibilityModeFromDoctype. Quirks for a
// non-html doctype name or a legacy public/system identifier, limited quirks
// for XHTML 1.0 Frameset/Transitional and HTML 4.01 Frameset/Transitional
// with a system identifier, no quirks otherwise.
fn CompatibilityModeFromDoctype(
    is_html: bool,
    public_id: &str,
    system_id: &str,
) -> CompatibilityMode {
    fn starts_with_ignoring_ascii_case(value: &str, prefix: &str) -> bool {
        value.len() >= prefix.len()
            && value.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
    }
    const QUIRKS_PUBLIC_ID_PREFIXES: &[&str] = &[
        "+//Silmaril//dtd html Pro v0r11 19970101//",
        "-//AdvaSoft Ltd//DTD HTML 3.0 asWedit + extensions//",
        "-//AS//DTD HTML 3.0 asWedit + extensions//",
        "-//IETF//DTD HTML 2.0 Level 1//",
        "-//IETF//DTD HTML 2.0 Level 2//",
        "-//IETF//DTD HTML 2.0 Strict Level 1//",
        "-//IETF//DTD HTML 2.0 Strict Level 2//",
        "-//IETF//DTD HTML 2.0 Strict//",
        "-//IETF//DTD HTML 2.0//",
        "-//IETF//DTD HTML 2.1E//",
        "-//IETF//DTD HTML 3.0//",
        "-//IETF//DTD HTML 3.2 Final//",
        "-//IETF//DTD HTML 3.2//",
        "-//IETF//DTD HTML 3//",
        "-//IETF//DTD HTML Level 0//",
        "-//IETF//DTD HTML Level 1//",
        "-//IETF//DTD HTML Level 2//",
        "-//IETF//DTD HTML Level 3//",
        "-//IETF//DTD HTML Strict Level 0//",
        "-//IETF//DTD HTML Strict Level 1//",
        "-//IETF//DTD HTML Strict Level 2//",
        "-//IETF//DTD HTML Strict Level 3//",
        "-//IETF//DTD HTML Strict//",
        "-//IETF//DTD HTML//",
        "-//Metrius//DTD Metrius Presentational//",
        "-//Microsoft//DTD Internet Explorer 2.0 HTML Strict//",
        "-//Microsoft//DTD Internet Explorer 2.0 HTML//",
        "-//Microsoft//DTD Internet Explorer 2.0 Tables//",
        "-//Microsoft//DTD Internet Explorer 3.0 HTML Strict//",
        "-//Microsoft//DTD Internet Explorer 3.0 HTML//",
        "-//Microsoft//DTD Internet Explorer 3.0 Tables//",
        "-//Netscape Comm. Corp.//DTD HTML//",
        "-//Netscape Comm. Corp.//DTD Strict HTML//",
        "-//O'Reilly and Associates//DTD HTML 2.0//",
        "-//O'Reilly and Associates//DTD HTML Extended 1.0//",
        "-//O'Reilly and Associates//DTD HTML Extended Relaxed 1.0//",
        "-//SoftQuad Software//DTD HoTMetaL PRO 6.0::19990601::extensions to HTML 4.0//",
        "-//SoftQuad//DTD HoTMetaL PRO 4.0::19971010::extensions to HTML 4.0//",
        "-//Spyglass//DTD HTML 2.0 Extended//",
        "-//SQ//DTD HTML 2.0 HoTMetaL + extensions//",
        "-//Sun Microsystems Corp.//DTD HotJava HTML//",
        "-//Sun Microsystems Corp.//DTD HotJava Strict HTML//",
        "-//W3C//DTD HTML 3 1995-03-24//",
        "-//W3C//DTD HTML 3.2 Draft//",
        "-//W3C//DTD HTML 3.2 Final//",
        "-//W3C//DTD HTML 3.2//",
        "-//W3C//DTD HTML 3.2S Draft//",
        "-//W3C//DTD HTML 4.0 Frameset//",
        "-//W3C//DTD HTML 4.0 Transitional//",
        "-//W3C//DTD HTML Experimental 19960712//",
        "-//W3C//DTD HTML Experimental 970421//",
        "-//W3C//DTD W3 HTML//",
        "-//W3O//DTD W3 HTML 3.0//",
        "-//WebTechs//DTD Mozilla HTML 2.0//",
        "-//WebTechs//DTD Mozilla HTML//",
    ];
    if !is_html
        || QUIRKS_PUBLIC_ID_PREFIXES
            .iter()
            .any(|prefix| starts_with_ignoring_ascii_case(public_id, prefix))
        || public_id.eq_ignore_ascii_case("-//W3O//DTD W3 HTML Strict 3.0//EN//")
        || public_id.eq_ignore_ascii_case("-/W3C/DTD HTML 4.0 Transitional/EN")
        || public_id.eq_ignore_ascii_case("HTML")
        || system_id
            .eq_ignore_ascii_case("http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd")
        || (system_id.is_empty()
            && starts_with_ignoring_ascii_case(public_id, "-//W3C//DTD HTML 4.01 Frameset//"))
        || (system_id.is_empty()
            && starts_with_ignoring_ascii_case(public_id, "-//W3C//DTD HTML 4.01 Transitional//"))
    {
        return CompatibilityMode::kQuirks;
    }
    if starts_with_ignoring_ascii_case(public_id, "-//W3C//DTD XHTML 1.0 Frameset//")
        || starts_with_ignoring_ascii_case(public_id, "-//W3C//DTD XHTML 1.0 Transitional//")
        || (!system_id.is_empty()
            && starts_with_ignoring_ascii_case(public_id, "-//W3C//DTD HTML 4.01 Frameset//"))
        || (!system_id.is_empty()
            && starts_with_ignoring_ascii_case(public_id, "-//W3C//DTD HTML 4.01 Transitional//"))
    {
        return CompatibilityMode::kLimitedQuirks;
    }
    CompatibilityMode::kNoQuirks
}

// cpp: html/html_parser.cc:225-233
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TableMode {
    kNone,
    kTable,
    kColumnGroup,
    kSection,
    kRow,
    kCell,
    kCaption,
}

// cpp: html/html_parser.cc:235-239
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StartTagDisposition {
    kProcessInBody,
    kFosterParent,
    kHandled,
}

// cpp: html/html_parser.cc:149-156,1107-1118
// The C++ document_ reference is accessed through site_ in Rust: the site
// already owns the document's exclusive borrow. Stable arena indices stand
// in for DOMNode* fields, with None preserving null formatting markers.
struct DocumentTreeBuilder<'a> {
    site_: HTMLConstructionSite<'a>,
    html_: Option<usize>,
    head_: Option<usize>,
    body_: Option<usize>,
    active_formatting_elements_: Vec<Option<usize>>,
    head_closed_: bool,
    scripting_flag_: bool,
    frameset_document_: bool,
    last_start_tag_was_html_: bool,
    current_script_start_: Option<HTMLSourcePosition>,
    pending_script_: Option<ParserScript>,
    fragment_context_: Option<usize>,
    // HTML "initial" insertion mode.  A document without a conforming
    // doctype enters quirks mode when the first non-space, non-comment token
    // is seen.  This is document state, so it must survive streaming pauses.
    in_initial_insertion_mode_: bool,
    // cpp: html_tree_builder.h include_shadow_roots_: whether a
    // `<template shadowrootmode>` attaches a declarative shadow root, chosen
    // at parser construction from the Document's allow state
    // (html_document_parser.cc:359-362,380-384).
    include_shadow_roots_: bool,
}

impl<'a> DocumentTreeBuilder<'a> {
    // cpp: html/html_parser.cc:151-156
    fn new(
        document: &'a mut PersistentDocument,
        host: &'a mut dyn HTMLParserHost,
        fragment_context: Option<usize>,
    ) -> Self {
        let mut site = HTMLConstructionSite::new(document, Some(host));
        if let Some(context) = fragment_context {
            site.PushAlreadyParsed(context);
        }
        Self {
            site_: site,
            html_: None,
            head_: None,
            body_: None,
            active_formatting_elements_: Vec::new(),
            head_closed_: false,
            scripting_flag_: false,
            frameset_document_: false,
            last_start_tag_was_html_: true,
            current_script_start_: None,
            pending_script_: None,
            fragment_context_: fragment_context,
            in_initial_insertion_mode_: fragment_context.is_none(),
            include_shadow_roots_: false,
        }
    }

    // html_tree_builder.cc:1300–1307. Fragment root is the actual
    // DocumentFragment; only adjusted-current-node queries use the context.
    fn AdjustedCurrentElement(&self) -> Option<usize> {
        self.site_.CurrentElement().or(self.fragment_context_)
    }

    // cpp: html/html_parser.cc:158-210
    fn Process(&mut self, token: &HTMLToken, token_position: HTMLSourcePosition) {
        if self.fragment_context_.is_none() {
            if self.in_initial_insertion_mode_ {
                match token.GetType() {
                    TokenType::kComment => {}
                    TokenType::kCharacter
                        if BufferToUtf8(token.Characters())
                            .bytes()
                            .all(|byte| byte.is_ascii_whitespace()) =>
                    {
                        // The HTML initial insertion mode ignores leading
                        // whitespace and continues looking for a doctype.
                        return;
                    }
                    TokenType::DOCTYPE => {
                        self.in_initial_insertion_mode_ = false;
                    }
                    _ => {
                        self.SetQuirksMode();
                        self.in_initial_insertion_mode_ = false;
                    }
                }
            } else if token.GetType() == TokenType::DOCTYPE {
                // A doctype outside the initial insertion mode is ignored.
                return;
            }
        }
        match token.GetType() {
            TokenType::DOCTYPE => {
                self.ProcessDoctype(token);
            }
            TokenType::kStartTag => {
                self.last_start_tag_was_html_ = true;
                let previous_current = self.site_.CurrentElement();
                let name = BufferToUtf8(token.GetName());
                self.ProcessStartTag(token);
                let current = self.site_.CurrentElement();
                if name == "script"
                    && current.is_some()
                    && current != previous_current
                    && LowerASCII(
                        self.site_
                            .OwnerDocument()
                            .Node(current.expect("current element"))
                            .Name()
                            .to_owned(),
                    ) == "script"
                {
                    self.current_script_start_ = Some(token_position);
                }
            }
            TokenType::kEndTag => {
                let current = self.site_.CurrentElement();
                let name = BufferToUtf8(token.GetName());
                let script = current.filter(|&node| {
                    name == "script"
                        && LowerASCII(self.site_.OwnerDocument().Node(node).Name().to_owned())
                            == "script"
                });
                self.ProcessEndTag(token);
                if let Some(script) = script.filter(|_| {
                    self.site_
                        .GetParserContentPolicy()
                        .ScriptingContentIsAllowed()
                }) {
                    self.pending_script_ = Some(ParserScript {
                        node_id: self.site_.OwnerDocument().Node(script).Id(),
                        start_position: self.current_script_start_.unwrap_or(token_position),
                    });
                    self.current_script_start_ = None;
                }
            }
            TokenType::kComment => {
                self.site_.InsertCommentUTF16(token.Comment().as_slice());
            }
            TokenType::kCharacter => {
                self.ProcessCharacters(token.Characters().as_slice());
            }
            TokenType::kProcessingInstruction => {
                let instruction = self.site_.OwnerDocumentMut().CreateProcessingInstruction(
                    BufferToUtf8(token.GetProcessingInstructionTarget()),
                    BufferToUtf8(token.Data()),
                );
                let parent = self.site_.CurrentNode();
                self.site_
                    .OwnerDocumentMut()
                    .AppendChild(parent, instruction);
            }
            TokenType::kEndOfFile | TokenType::kUninitialized => return,
        }
    }

    // cpp: html/html_parser.cc:212
    fn LastStartTagWasHTML(&self) -> bool {
        self.last_start_tag_was_html_
    }

    // cpp: html/html_parser.cc:214-218
    fn TakePendingScript(&mut self) -> Option<ParserScript> {
        let result = self.pending_script_;
        self.pending_script_ = None;
        result
    }

    // cpp: html/html_parser.cc:220-222
    fn Finish(&mut self) {
        // HTMLTreeBuilder::ProcessEndOfFile (html_tree_builder.cc): EOF in
        // the initial, before-html, before-head, in-head and after-head modes
        // runs each mode's default action, which inserts the implied
        // <html>, <head> and <body>; a Document never ends without a body
        // unless it is a frameset Document. Fragments have their context.
        if self.fragment_context_.is_none() && !self.frameset_document_ && self.body_.is_none() {
            self.EnsureBody();
        }
        while self.site_.CurrentElement().is_some() {
            self.site_.Pop();
        }
        if self.fragment_context_.is_none() {
            self.site_
                .OwnerDocument()
                .ClearPendingParsingRenderBlockingElements();
        }
    }

    // cpp: html/html_parser.cc:241-253
    fn SameFormattingElement(a: &DOMNode, b: &DOMNode) -> bool {
        a.QualifiedNameUTF16() == b.QualifiedNameUTF16()
            && a.AttributesUTF16() == b.AttributesUTF16()
    }

    // cpp: html/html_parser.cc:255-258
    fn CloneElement(&mut self, source: usize) -> usize {
        // Keep Element::IsValue, which is independent of later is-attribute
        // mutation, on the canonical clone path (element.cc:1276-1282).
        self.site_.OwnerDocumentMut().CloneNode(source, false)
    }

    // cpp: html/html_parser.cc:260-262
    fn FormattingIterator(&self, node: usize) -> Option<usize> {
        self.active_formatting_elements_
            .iter()
            .position(|&entry| entry == Some(node))
    }

    // cpp: html/html_parser.cc:264-283
    fn AddActiveFormattingElement(&mut self, element: usize) {
        let mut identical = Vec::new();
        let mut scope_begin = 0;
        for index in (1..=self.active_formatting_elements_.len()).rev() {
            if self.active_formatting_elements_[index - 1].is_none() {
                scope_begin = index;
                break;
            }
        }
        for index in scope_begin..self.active_formatting_elements_.len() {
            let other = self.active_formatting_elements_[index]
                .expect("formatting marker cannot occur after last marker");
            let document = self.site_.OwnerDocument();
            if Self::SameFormattingElement(document.Node(other), document.Node(element)) {
                identical.push(index);
            }
        }
        if identical.len() >= 3 {
            self.active_formatting_elements_.remove(identical[0]);
        }
        self.active_formatting_elements_.push(Some(element));
    }

    // cpp: html/html_parser.cc:285-306
    fn ReconstructActiveFormattingElements(&mut self, foster_parent: bool) -> bool {
        if self.active_formatting_elements_.is_empty() {
            return false;
        }
        let last = self.active_formatting_elements_.last().copied().flatten();
        if last.is_none_or(|node| self.site_.HasNodeInOpenElements(node)) {
            return false;
        }
        let mut index = self.active_formatting_elements_.len() - 1;
        while index > 0 {
            let previous = self.active_formatting_elements_[index - 1];
            if previous.is_none_or(|node| self.site_.HasNodeInOpenElements(node)) {
                break;
            }
            index -= 1;
        }
        let mut reconstructed = false;
        while index < self.active_formatting_elements_.len() {
            let old = self.active_formatting_elements_[index]
                .expect("active formatting entry must follow the last marker");
            let foster_this = foster_parent && self.CurrentCausesFosterParenting();
            let replacement = self.site_.InsertReconstructedFormattingElement(old);
            if foster_this {
                self.site_.InsertAtFosterParent(replacement);
            }
            self.active_formatting_elements_[index] = Some(replacement);
            reconstructed = true;
            index += 1;
        }
        reconstructed
    }

    // cpp: html/html_parser.cc:308-388
    fn CallTheAdoptionAgency(&mut self, subject: &str) {
        for _outer in 0..8 {
            let mut formatting = None;
            for index in (0..self.active_formatting_elements_.len()).rev() {
                let Some(node) = self.active_formatting_elements_[index] else {
                    break;
                };
                if self.site_.OwnerDocument().Node(node).IsHTMLElement(subject) {
                    formatting = Some(index);
                    break;
                }
            }
            let Some(formatting_index) = formatting else {
                if self.HasInScope(subject) {
                    self.site_.PopUntil(subject);
                }
                return;
            };
            let formatting_element = self.active_formatting_elements_[formatting_index]
                .expect("formatting entry must contain a node");
            if !self.site_.HasNodeInOpenElements(formatting_element) {
                self.active_formatting_elements_.remove(formatting_index);
                return;
            }
            // html_tree_builder.cc CallTheAdoptionAgency: a formatting
            // element that is open but not in scope is a parse error and the
            // token is ignored.
            if !self.NodeInScope(formatting_element) {
                return;
            }

            let open = self.site_.OpenElements();
            let open_formatting = open
                .iter()
                .position(|&node| node == formatting_element)
                .expect("formatting element must be open");
            let mut furthest_block = None;
            for &node in &open[open_formatting + 1..] {
                if IsSpecialElement(self.site_.OwnerDocument().Node(node).Name()) {
                    furthest_block = Some(node);
                    break;
                }
            }
            let Some(furthest_block) = furthest_block else {
                self.site_.PopUntil(subject);
                self.active_formatting_elements_.remove(formatting_index);
                return;
            };
            let Some(common_ancestor) = self.site_.OpenElementBefore(formatting_element) else {
                return;
            };
            let mut bookmark = formatting_index;
            let mut node = furthest_block;
            let mut last_node = furthest_block;
            for inner in 1.. {
                let Some(previous) = self.site_.OpenElementBefore(node) else {
                    break;
                };
                node = previous;
                if node == formatting_element {
                    break;
                }
                let mut active = self.FormattingIterator(node);
                if inner > 3 {
                    if let Some(index) = active {
                        self.active_formatting_elements_.remove(index);
                        active = None;
                    }
                }
                let Some(active_index) = active else {
                    self.site_.RemoveFromOpenElements(node);
                    continue;
                };
                let replacement = self.CloneElement(node);
                self.active_formatting_elements_[active_index] = Some(replacement);
                self.site_.ReplaceInOpenElements(node, replacement);
                if last_node == furthest_block {
                    bookmark = active_index + 1;
                }
                self.site_
                    .OwnerDocumentMut()
                    .AppendChild(replacement, last_node);
                last_node = replacement;
            }
            let common_name = self
                .site_
                .OwnerDocument()
                .Node(common_ancestor)
                .Name()
                .to_owned();
            if IsOneOf(&common_name, &["table", "tbody", "tfoot", "thead", "tr"]) {
                self.site_.InsertAtFosterParent(last_node);
            } else {
                self.site_
                    .OwnerDocumentMut()
                    .AppendChild(common_ancestor, last_node);
            }

            let replacement = self.CloneElement(formatting_element);
            self.site_
                .OwnerDocumentMut()
                .TakeAllChildren(furthest_block, replacement);
            self.site_
                .OwnerDocumentMut()
                .AppendChild(furthest_block, replacement);
            if let Some(index) = self.FormattingIterator(formatting_element) {
                self.active_formatting_elements_.remove(index);
            }
            bookmark = bookmark.min(self.active_formatting_elements_.len());
            self.active_formatting_elements_
                .insert(bookmark, Some(replacement));
            self.site_.RemoveFromOpenElements(formatting_element);
            self.site_
                .InsertInOpenElementsAfter(furthest_block, replacement);
        }
    }

    // cpp: html/html_parser.cc:390-392
    fn InsideTemplate(&self) -> bool {
        // html_tree_builder.cc HTMLTreeBuilder (fragment constructor): a
        // fragment parsed for a <template> context (template.innerHTML,
        // Lit's and other libraries' template strings) starts with
        // kTemplateContentsMode on the stack of template insertion modes,
        // so its <tr>, <td>, <col>... take the template's table modes even
        // though the template itself is not an open element.
        self.site_.HasInOpenElements("template")
            || self.fragment_context_.is_some_and(|context| {
                self.site_
                    .OwnerDocument()
                    .Node(context)
                    .IsElement("template", DOMNamespace::kHTML)
            })
    }

    // cpp: html/html_parser.cc:404-420
    fn CurrentTableMode(&self) -> TableMode {
        for &entry in self.site_.OpenElements().iter().rev() {
            let entry = if self.site_.OwnerDocument().Node(entry).Type()
                == DOMNodeType::kDocumentFragment
            {
                self.fragment_context_.unwrap_or(entry)
            } else {
                entry
            };
            let node = self.site_.OwnerDocument().Node(entry);
            if node.Namespace() != DOMNamespace::kHTML {
                continue;
            }
            if node.Name() == "td" || node.Name() == "th" {
                return TableMode::kCell;
            }
            if node.Name() == "tr" {
                return TableMode::kRow;
            }
            if IsOneOf(node.Name(), &["tbody", "thead", "tfoot"]) {
                return TableMode::kSection;
            }
            if node.Name() == "caption" {
                return TableMode::kCaption;
            }
            if node.Name() == "colgroup" {
                return TableMode::kColumnGroup;
            }
            if node.Name() == "table" {
                return TableMode::kTable;
            }
            if node.Name() == "template" || node.Name() == "html" {
                break;
            }
        }
        TableMode::kNone
    }

    // cpp: html/html_parser.cc:422-428
    fn CurrentCausesFosterParenting(&self) -> bool {
        let Some(current) = self.site_.CurrentElement() else {
            return false;
        };
        let node = self.site_.OwnerDocument().Node(current);
        node.Namespace() == DOMNamespace::kHTML
            && IsOneOf(node.Name(), &["table", "tbody", "tfoot", "thead", "tr"])
    }

    // cpp: html/html_parser.cc:429-436
    fn ClearStackBackTo(&mut self, names: &[&str]) {
        while let Some(current) = self.site_.CurrentElement() {
            let node = self.site_.OwnerDocument().Node(current);
            if node.Namespace() == DOMNamespace::kHTML && IsOneOf(node.Name(), names) {
                return;
            }
            self.site_.Pop();
        }
    }

    // cpp: html/html_parser.cc:438-452
    fn CloseCell(&mut self) {
        let open = self.site_.OpenElements().to_vec();
        for entry in open.into_iter().rev() {
            if self.site_.OwnerDocument().Node(entry).IsHTMLElement("td") {
                self.site_.PopUntil("td");
                self.ClearActiveFormattingThroughLastMarker();
                return;
            }
            if self.site_.OwnerDocument().Node(entry).IsHTMLElement("th") {
                self.site_.PopUntil("th");
                self.ClearActiveFormattingThroughLastMarker();
                return;
            }
        }
    }

    // cpp: html/html_parser.cc:454-457
    fn InsertCell(&mut self, token: &HTMLToken) {
        self.site_
            .InsertElementFromToken(token, DOMNamespace::kHTML);
        self.active_formatting_elements_.push(None);
    }

    // html_construction_site.cc:114-121,1678-1690.
    fn GenerateImpliedEndTags(&mut self, exclusion: Option<&str>) {
        while let Some(node) = self.site_.CurrentElement() {
            let node = self.site_.OwnerDocument().Node(node);
            if node.Namespace() != DOMNamespace::kHTML
                || exclusion == Some(node.Name())
                || !IsOneOf(
                    node.Name(),
                    &[
                        "dd", "dt", "li", "optgroup", "option", "p", "rb", "rp", "rt", "rtc",
                    ],
                )
            {
                break;
            }
            self.site_.Pop();
        }
    }
    // html_tree_builder.cc:856-925,1059-1065,1096-1156. In the pinned
    // revision select uses the ordinary in-body content model; there is no
    // InSelect insertion mode which suppresses button/selectedcontent/div.
    fn ProcessSelectRelatedStartTag(&mut self, name: &str) -> StartTagDisposition {
        let in_select = self.HasInScope("select");
        if name == "button" && self.HasInScope("button") {
            self.GenerateImpliedEndTags(None);
            self.site_.PopUntil("button");
        }
        if name == "select" {
            if self.fragment_context_.is_some_and(|node| {
                self.site_
                    .OwnerDocument()
                    .Node(node)
                    .IsHTMLElement("select")
            }) {
                return StartTagDisposition::kHandled;
            }
            if in_select {
                self.GenerateImpliedEndTags(None);
                self.site_.PopUntil("select");
                return StartTagDisposition::kHandled;
            }
        }
        if in_select {
            match name {
                "input" => {
                    let current = self.site_.CurrentElement().expect("select in scope");
                    let document = self.site_.OwnerDocument();
                    let parent_select = document.Node(current).IsHTMLElement("select");
                    let parent_option_optgroup = document.Node(current).IsHTMLElement("option")
                        || document.Node(current).IsHTMLElement("optgroup");
                    let enabled = document.InputInSelectEnabled();
                    let mut add_select_end_tag = !enabled;
                    if enabled && (parent_select || parent_option_optgroup) {
                        add_select_end_tag = true;
                    }
                    if enabled && parent_select && !document.SelectWasOptionInserted(current) {
                        add_select_end_tag = false;
                    }
                    if add_select_end_tag {
                        self.GenerateImpliedEndTags(None);
                        self.site_.PopUntil("select");
                    }
                }
                "option" => self.GenerateImpliedEndTags(Some("optgroup")),
                "optgroup" | "hr" => self.GenerateImpliedEndTags(None),
                _ => {}
            }
        } else if (name == "option" || name == "optgroup")
            && self.site_.CurrentElement().is_some_and(|node| {
                self.site_
                    .OwnerDocument()
                    .Node(node)
                    .IsHTMLElement("option")
            })
        {
            self.site_.Pop();
        }
        StartTagDisposition::kProcessInBody
    }

    // cpp: html/html_parser.cc:500-612
    fn ProcessStartTagInTable(&mut self, token: &HTMLToken, name: &str) -> StartTagDisposition {
        loop {
            match self.CurrentTableMode() {
                TableMode::kNone => return StartTagDisposition::kProcessInBody,
                // html_tree_builder.cc:1579-1596 (kInCellMode): only
                // caption/col/colgroup, td/th, tr and tbody/tfoot/thead close
                // the cell; every other tag, a nested <table> included, is
                // processed in body (a table inside a cell).
                TableMode::kCell => {
                    if !IsOneOf(
                        name,
                        &[
                            "caption", "col", "colgroup", "tbody", "td", "tfoot", "th", "thead",
                            "tr",
                        ],
                    ) {
                        return StartTagDisposition::kProcessInBody;
                    }
                    self.CloseCell();
                    continue;
                }
                // html_tree_builder.cc:1486-1502 (kInCaptionMode): the same
                // table-part list ends the caption; <table> is processed in
                // body.
                TableMode::kCaption => {
                    if !IsOneOf(
                        name,
                        &[
                            "caption", "col", "colgroup", "tbody", "tfoot", "thead", "tr", "td",
                            "th",
                        ],
                    ) {
                        return StartTagDisposition::kProcessInBody;
                    }
                    self.site_.PopUntil("caption");
                    self.ClearActiveFormattingThroughLastMarker();
                    continue;
                }
                TableMode::kRow => {
                    if name == "td" || name == "th" {
                        self.ClearStackBackTo(&["tr", "template", "html"]);
                        self.InsertCell(token);
                        return StartTagDisposition::kHandled;
                    }
                    if name == "tr"
                        || IsOneOf(
                            name,
                            &[
                                "caption", "col", "colgroup", "tbody", "tfoot", "thead", "table",
                            ],
                        )
                    {
                        self.site_.PopUntil("tr");
                        continue;
                    }
                    return if self.CurrentCausesFosterParenting() {
                        StartTagDisposition::kFosterParent
                    } else {
                        StartTagDisposition::kProcessInBody
                    };
                }
                TableMode::kSection => {
                    if name == "tr" {
                        self.ClearStackBackTo(&["tbody", "thead", "tfoot", "template", "html"]);
                        self.site_
                            .InsertElementFromToken(token, DOMNamespace::kHTML);
                        return StartTagDisposition::kHandled;
                    }
                    if name == "td" || name == "th" {
                        self.ClearStackBackTo(&["tbody", "thead", "tfoot", "template", "html"]);
                        self.site_
                            .InsertElement("tr".to_owned(), Vec::new(), DOMNamespace::kHTML);
                        self.InsertCell(token);
                        return StartTagDisposition::kHandled;
                    }
                    if IsOneOf(
                        name,
                        &[
                            "caption", "col", "colgroup", "tbody", "tfoot", "thead", "table",
                        ],
                    ) {
                        let current = self.site_.CurrentElement();
                        self.ClearStackBackTo(&["tbody", "thead", "tfoot", "template", "html"]);
                        if self.site_.CurrentElement().is_some_and(|node| {
                            IsOneOf(
                                self.site_.OwnerDocument().Node(node).Name(),
                                &["tbody", "thead", "tfoot"],
                            )
                        }) {
                            self.site_.Pop();
                        } else if current.is_some() {
                            return StartTagDisposition::kHandled;
                        }
                        continue;
                    }
                    return if self.CurrentCausesFosterParenting() {
                        StartTagDisposition::kFosterParent
                    } else {
                        StartTagDisposition::kProcessInBody
                    };
                }
                TableMode::kColumnGroup => {
                    if name == "col" {
                        self.site_
                            .InsertElementFromToken(token, DOMNamespace::kHTML);
                        self.site_.Pop();
                        return StartTagDisposition::kHandled;
                    }
                    self.site_.PopUntil("colgroup");
                    continue;
                }
                TableMode::kTable => {
                    if name == "caption" {
                        self.ClearStackBackTo(&["table", "template", "html"]);
                        self.site_
                            .InsertElementFromToken(token, DOMNamespace::kHTML);
                        self.active_formatting_elements_.push(None);
                        return StartTagDisposition::kHandled;
                    }
                    if name == "colgroup" {
                        self.ClearStackBackTo(&["table", "template", "html"]);
                        self.site_
                            .InsertElementFromToken(token, DOMNamespace::kHTML);
                        return StartTagDisposition::kHandled;
                    }
                    if name == "col" {
                        self.ClearStackBackTo(&["table", "template", "html"]);
                        self.site_.InsertElement(
                            "colgroup".to_owned(),
                            Vec::new(),
                            DOMNamespace::kHTML,
                        );
                        continue;
                    }
                    if IsOneOf(name, &["tbody", "tfoot", "thead"]) {
                        self.ClearStackBackTo(&["table", "template", "html"]);
                        self.site_
                            .InsertElementFromToken(token, DOMNamespace::kHTML);
                        return StartTagDisposition::kHandled;
                    }
                    if name == "tr" {
                        self.ClearStackBackTo(&["table", "template", "html"]);
                        self.site_.InsertElement(
                            "tbody".to_owned(),
                            Vec::new(),
                            DOMNamespace::kHTML,
                        );
                        continue;
                    }
                    if name == "td" || name == "th" {
                        self.ClearStackBackTo(&["table", "template", "html"]);
                        self.site_.InsertElement(
                            "tbody".to_owned(),
                            Vec::new(),
                            DOMNamespace::kHTML,
                        );
                        self.site_
                            .InsertElement("tr".to_owned(), Vec::new(), DOMNamespace::kHTML);
                        self.InsertCell(token);
                        return StartTagDisposition::kHandled;
                    }
                    if name == "table" {
                        self.site_.PopUntil("table");
                        continue;
                    }
                    return if self.CurrentCausesFosterParenting() {
                        StartTagDisposition::kFosterParent
                    } else {
                        StartTagDisposition::kProcessInBody
                    };
                }
            }
        }
    }

    // html_tree_builder.cc:1738-1755. Select content uses this generic
    // end-tag branch for option, optgroup and selectedcontent.
    fn ProcessSelectContentEndTag(&mut self, name: &str) {
        let mut match_node = None;
        for &node in self.site_.OpenElements().iter().rev() {
            let element = self.site_.OwnerDocument().Node(node);
            if element.IsHTMLElement(name) {
                match_node = Some(node);
                break;
            }
            let special = match element.Namespace() {
                DOMNamespace::kHTML => IsSpecialElement(element.Name()),
                DOMNamespace::kMathML => IsOneOf(
                    element.Name(),
                    &["mi", "mo", "mn", "ms", "mtext", "annotation-xml"],
                ),
                DOMNamespace::kSVG => IsOneOf(element.Name(), &["foreignObject", "desc", "title"]),
                _ => false,
            };
            if special || element.Type() == DOMNodeType::kDocumentFragment {
                return;
            }
        }
        if match_node.is_some() {
            self.GenerateImpliedEndTags(Some(name));
            self.site_.PopUntil(name);
        }
    }

    // cpp: html/html_parser.cc:644-727
    fn ProcessEndTagInTable(&mut self, name: &str) -> bool {
        loop {
            match self.CurrentTableMode() {
                TableMode::kNone => return false,
                TableMode::kCell => {
                    if name == "td" || name == "th" {
                        if self.HasInScope(name) {
                            self.CloseCell();
                        }
                        return true;
                    }
                    if IsOneOf(name, &["table", "tbody", "tfoot", "thead", "tr"]) {
                        self.CloseCell();
                        continue;
                    }
                    return false;
                }
                TableMode::kCaption => {
                    if name == "caption" {
                        self.site_.PopUntil("caption");
                        self.ClearActiveFormattingThroughLastMarker();
                        return true;
                    }
                    if name == "table" {
                        self.site_.PopUntil("caption");
                        self.ClearActiveFormattingThroughLastMarker();
                        continue;
                    }
                    if IsOneOf(
                        name,
                        &[
                            "body", "col", "colgroup", "html", "tbody", "td", "tfoot", "th",
                            "thead", "tr",
                        ],
                    ) {
                        return true;
                    }
                    return false;
                }
                TableMode::kRow => {
                    if name == "tr" {
                        self.site_.PopUntil("tr");
                        return true;
                    }
                    if IsOneOf(name, &["table", "tbody", "tfoot", "thead"]) {
                        self.site_.PopUntil("tr");
                        continue;
                    }
                    if name == "td" || name == "th" {
                        return true;
                    }
                    return false;
                }
                TableMode::kSection => {
                    let mut section = None;
                    for &entry in self.site_.OpenElements().iter().rev() {
                        let node = self.site_.OwnerDocument().Node(entry);
                        if node.IsHTMLElement("tbody")
                            || node.IsHTMLElement("thead")
                            || node.IsHTMLElement("tfoot")
                        {
                            section = Some(entry);
                            break;
                        }
                    }
                    if IsOneOf(name, &["tbody", "tfoot", "thead"]) {
                        if section.is_some_and(|entry| {
                            self.site_.OwnerDocument().Node(entry).Name() == name
                        }) {
                            self.site_.PopUntil(name);
                        }
                        return true;
                    }
                    if name == "table" {
                        if let Some(section) = section {
                            let section_name =
                                self.site_.OwnerDocument().Node(section).Name().to_owned();
                            self.site_.PopUntil(&section_name);
                        }
                        continue;
                    }
                    if IsOneOf(
                        name,
                        &[
                            "body", "caption", "col", "colgroup", "html", "td", "th", "tr",
                        ],
                    ) {
                        return true;
                    }
                    return false;
                }
                TableMode::kColumnGroup => {
                    if name == "colgroup" {
                        self.site_.PopUntil("colgroup");
                        return true;
                    }
                    if name == "col" {
                        return true;
                    }
                    self.site_.PopUntil("colgroup");
                    continue;
                }
                TableMode::kTable => {
                    if name == "table" {
                        self.site_.PopUntil("table");
                        return true;
                    }
                    if IsOneOf(
                        name,
                        &[
                            "body", "caption", "col", "colgroup", "html", "tbody", "td", "tfoot",
                            "th", "thead", "tr",
                        ],
                    ) {
                        return true;
                    }
                    return false;
                }
            }
        }
    }

    // html_element_stack.cc:47-82,421-431,477-479.
    fn HasInScope(&self, name: &str) -> bool {
        self.InScopeMatching(|_, node| node.IsHTMLElement(name))
    }

    // html_element_stack.cc:421-431 InScope(Element*).
    fn NodeInScope(&self, target: usize) -> bool {
        self.InScopeMatching(|entry, _| entry == target)
    }

    fn InScopeMatching(&self, matches: impl Fn(usize, &DOMNode) -> bool) -> bool {
        for &entry in self.site_.OpenElements().iter().rev() {
            let node = self.site_.OwnerDocument().Node(entry);
            if matches(entry, node) {
                return true;
            }
            let marker = match node.Namespace() {
                DOMNamespace::kHTML => IsOneOf(
                    node.Name(),
                    &[
                        "caption", "applet", "html", "marquee", "object", "table", "td",
                        "template", "th", "select",
                    ],
                ),
                DOMNamespace::kMathML => IsOneOf(
                    node.Name(),
                    &["mi", "mo", "mn", "ms", "mtext", "annotation-xml"],
                ),
                DOMNamespace::kSVG => IsOneOf(node.Name(), &["foreignObject", "desc", "title"]),
                _ => false,
            };
            if marker || node.Type() == DOMNodeType::kDocumentFragment {
                return false;
            }
        }
        false
    }

    // html_tree_builder.cc:638-656 ProcessCloseWhenNestedTag: walk the stack
    // of open elements from the current node; a matching item is closed with
    // a fake end tag, and the walk stops at any special element other than
    // address, div and p.
    fn ProcessCloseWhenNestedTag(&mut self, close_names: &[&str]) {
        let open = self.site_.OpenElements().to_vec();
        for entry in open.into_iter().rev() {
            let node = self.site_.OwnerDocument().Node(entry);
            if node.Namespace() == DOMNamespace::kHTML && IsOneOf(node.Name(), close_names) {
                // html_tree_builder.cc:2282-2300 ProcessEndTagForInBody (kLi,
                // kDd, kDt): generate implied end tags except the item, then
                // pop until it is popped.
                let item_name = node.Name().to_owned();
                self.GenerateImpliedEndTags(Some(item_name.as_str()));
                self.site_.PopUntil(&item_name);
                break;
            }
            if node.Type() == DOMNodeType::kDocumentFragment {
                break;
            }
            if Self::IsSpecialNode(node)
                && !(node.Namespace() == DOMNamespace::kHTML
                    && IsOneOf(node.Name(), &["address", "div", "p"]))
            {
                break;
            }
        }
        // html_tree_builder.cc:654 ProcessFakePEndTagIfPInButtonScope.
        if self.HasInScope("p") {
            self.site_.PopUntil("p");
        }
    }

    // html_stack_item.h:118-165 HTMLStackItem::IsSpecialNode: the HTML
    // special elements plus the MathML and SVG scope boundaries.
    fn IsSpecialNode(node: &DOMNode) -> bool {
        match node.Namespace() {
            DOMNamespace::kHTML => IsSpecialElement(node.Name()),
            DOMNamespace::kMathML => IsOneOf(
                node.Name(),
                &["mi", "mo", "mn", "ms", "mtext", "annotation-xml"],
            ),
            DOMNamespace::kSVG => IsOneOf(node.Name(), &["foreignObject", "desc", "title"]),
            _ => false,
        }
    }

    // html_formatting_element_list.cc:56-68 ClosestElementInScopeWithName:
    // the last entry with `name` after the last marker.
    fn ClosestActiveFormattingElementWithName(&self, name: &str) -> Option<usize> {
        for entry in self.active_formatting_elements_.iter().rev() {
            let node = (*entry)?;
            if self.site_.OwnerDocument().Node(node).IsHTMLElement(name) {
                return Some(node);
            }
        }
        None
    }

    // cpp: html/html_parser.cc:744-756
    fn HasInListItemScope(&self, name: &str) -> bool {
        for &entry in self.site_.OpenElements().iter().rev() {
            let node = self.site_.OwnerDocument().Node(entry);
            if node.IsHTMLElement(name) {
                return true;
            }
            if node.IsHTMLElement("ol")
                || node.IsHTMLElement("ul")
                || node.IsHTMLElement("template")
                || node.IsHTMLElement("html")
            {
                return false;
            }
        }
        false
    }

    // cpp: html/html_parser.cc:758-764
    fn ClearActiveFormattingThroughLastMarker(&mut self) {
        while !self.active_formatting_elements_.is_empty() {
            let entry = self
                .active_formatting_elements_
                .pop()
                .expect("nonempty formatting list");
            if entry.is_none() {
                return;
            }
        }
    }

    // cpp: html/html_parser.cc:775-786
    fn InsertTemplate(&mut self, token: &HTMLToken) {
        if !self.InsideTemplate() && self.fragment_context_.is_none() {
            if !self.head_closed_ {
                self.EnsureHead();
            } else {
                self.EnsureBody();
            }
        }
        // cpp: html_tree_builder.cc:1245-1254 ProcessTemplateStartTag.
        let declarative_shadow_root_mode = self.DeclarativeShadowRootModeFromToken(token);
        self.site_
            .InsertHTMLTemplateElement(token, declarative_shadow_root_mode);
        self.active_formatting_elements_.push(None);
    }

    // cpp: html_tree_builder.cc:1216-1242 DeclarativeShadowRootModeFromToken:
    // the shadowrootmode value when this parser includes declarative shadow
    // roots, else none (Chromium only counts and warns on the console).
    fn DeclarativeShadowRootModeFromToken(&self, token: &HTMLToken) -> Option<String> {
        let mode = token
            .Attributes()
            .iter()
            .find(|attribute| attribute.GetName().Utf8() == "shadowrootmode")?
            .Value()
            .Utf8();
        self.include_shadow_roots_.then_some(mode)
    }

    // cpp: html/html_parser.cc:788-793
    fn EnsureHtml(&mut self) -> usize {
        if let Some(html) = self.html_ {
            return html;
        }
        let html = self
            .site_
            .InsertElement("html".to_owned(), Vec::new(), DOMNamespace::kHTML);
        self.html_ = Some(html);
        html
    }

    // cpp: html/html_parser.cc:795-803
    fn EnsureHead(&mut self) -> usize {
        self.EnsureHtml();
        if let Some(head) = self.head_ {
            return head;
        }
        while self.site_.CurrentElement() != self.html_ {
            self.site_.Pop();
        }
        let head = self
            .site_
            .InsertElement("head".to_owned(), Vec::new(), DOMNamespace::kHTML);
        self.head_ = Some(head);
        head
    }

    // html_tree_builder.cc DefaultForBeforeHead (ProcessFakeStartTag(kHead)):
    // content that leaves the "before head" insertion mode of a document
    // first inserts an implied head element; the "in head" default then
    // pops it again. Fragment parsing never creates one.
    fn EnsureImpliedHead(&mut self) {
        if self.fragment_context_.is_none() && self.head_.is_none() && self.body_.is_none() {
            self.EnsureHead();
        }
    }

    // cpp: html/html_parser.cc:805-820
    fn EnsureBody(&mut self) -> usize {
        self.EnsureHtml();
        self.EnsureImpliedHead();
        if self.site_.HasInOpenElements("head") {
            self.site_.PopUntil("head");
        }
        self.head_closed_ = true;
        if self.body_.is_none() {
            while self.site_.CurrentElement() != self.html_ {
                self.site_.Pop();
            }
            if self.fragment_context_.is_none() && !self.site_.BuildsDetachedDocument() {
                self.site_.OwnerDocument().WillInsertBody();
            }
            self.body_ = Some(self.site_.InsertElement(
                "body".to_owned(),
                Vec::new(),
                DOMNamespace::kHTML,
            ));
        } else if !self.site_.HasInOpenElements("body") {
            while self.site_.CurrentElement() != self.html_ {
                self.site_.Pop();
            }
            self.site_
                .PushAlreadyParsed(self.body_.expect("body node exists"));
        }
        self.body_.expect("body node exists")
    }

    // cpp: html/html_parser.cc:822-830
    fn MergeAttributes(&mut self, element: usize, token: &HTMLToken) {
        for attribute in token.Attributes() {
            let name = attribute.GetName().Utf8();
            if self
                .site_
                .OwnerDocument()
                .Node(element)
                .FindAttribute(&name)
                .is_none()
            {
                self.site_.OwnerDocumentMut().SetAttribute(
                    element,
                    DOMAttribute {
                        local_name: name,
                        value: attribute.Value().Utf8(),
                        ..Default::default()
                    },
                );
            }
        }
    }

    // cpp: html/html_parser.cc:832-843
    fn ProcessDoctype(&mut self, token: &HTMLToken) {
        if self.fragment_context_.is_some() {
            return;
        }
        let root = self.site_.DocumentNode();
        let doctype = self.site_.OwnerDocumentMut().CreateDocumentType(
            BufferToUtf8(token.GetName()),
            IdentifierToUtf8(token.PublicIdentifier()),
            IdentifierToUtf8(token.SystemIdentifier()),
        );
        self.site_.OwnerDocumentMut().AppendChild(root, doctype);
        // html_construction_site.cc InsertDoctype: a force-quirks token sets
        // quirks mode, otherwise SetCompatibilityModeFromDoctype. The arena
        // keeps one compatibility mode, its frame Document's; a DOMParser
        // Document's own mode is not stored yet, so its parse never writes it.
        let mode = if token.ForceQuirks() {
            CompatibilityMode::kQuirks
        } else {
            CompatibilityModeFromDoctype(
                self.site_.OwnerDocument().Node(doctype).Name() == "html",
                &IdentifierToUtf8(token.PublicIdentifier()),
                &IdentifierToUtf8(token.SystemIdentifier()),
            )
        };
        if !self.site_.BuildsDetachedDocument() {
            self.site_.OwnerDocumentMut().SetCompatibilityMode(mode);
        }
    }

    /// Document::SetCompatibilityMode(kQuirksMode) of the Document being
    /// built. The arena keeps one compatibility mode, its frame Document's;
    /// a DOMParser Document's own mode is not stored yet, so its parse never
    /// writes the frame Document's.
    fn SetQuirksMode(&mut self) {
        if self.site_.BuildsDetachedDocument() {
            return;
        }
        self.site_
            .OwnerDocumentMut()
            .SetCompatibilityMode(CompatibilityMode::kQuirks);
    }

    // cpp: html/html_parser.cc:844-1006
    fn ProcessStartTag(&mut self, token: &HTMLToken) {
        let name = BufferToUtf8(token.GetName());
        if !self.site_.GetParserContentPolicy().PluginContentIsAllowed()
            && IsOneOf(&name, &["applet", "object", "embed"])
            && self.site_.CurrentElement().is_none_or(|current| {
                let node = self.site_.OwnerDocument().Node(current);
                node.Namespace() == DOMNamespace::kHTML || ProcessesStartTagAsHTML(node, &name)
            })
        {
            return;
        }
        let initial_current = self.AdjustedCurrentElement();
        let process_template_as_html = initial_current.is_none_or(|current| {
            let node = self.site_.OwnerDocument().Node(current);
            node.Namespace() == DOMNamespace::kHTML || ProcessesStartTagAsHTML(node, &name)
        });
        if name == "template" && process_template_as_html {
            self.InsertTemplate(token);
            return;
        }
        let in_template = self.InsideTemplate();
        if in_template && name == "html" {
            // html_tree_builder.cc:ProcessHtmlStartTagForInBody: an open
            // template causes this token to be ignored, including fragments.
            return;
        }
        if in_template && IsOneOf(&name, &["head", "body", "frameset"]) {
            return;
        }
        if in_template
            && IsOneOf(
                &name,
                &[
                    "base", "basefont", "bgsound", "link", "meta", "noframes", "script", "style",
                    "title", "noscript",
                ],
            )
        {
            self.site_
                .InsertElementFromToken(token, DOMNamespace::kHTML);
            if IsVoidElement(&name) {
                self.site_.Pop();
            }
            return;
        }
        if self.fragment_context_.is_some() && IsOneOf(&name, &["html", "head", "body"]) {
            return;
        }
        if self.fragment_context_.is_none() && name == "html" {
            if self.html_.is_none() {
                self.html_ = Some(
                    self.site_
                        .InsertElementFromToken(token, DOMNamespace::kHTML),
                );
            } else {
                self.MergeAttributes(self.html_.expect("html element exists"), token);
            }
            return;
        }
        if self.fragment_context_.is_none() && name == "head" {
            self.EnsureHtml();
            if self.head_.is_none() {
                while self.site_.CurrentElement() != self.html_ {
                    self.site_.Pop();
                }
                self.head_ = Some(
                    self.site_
                        .InsertElementFromToken(token, DOMNamespace::kHTML),
                );
            }
            return;
        }
        if self.fragment_context_.is_none()
            && !self.head_closed_
            && IsOneOf(
                &name,
                &[
                    "base", "basefont", "bgsound", "link", "meta", "noframes", "script", "style",
                    "title", "noscript",
                ],
            )
        {
            self.EnsureHead();
            self.site_
                .InsertElementFromToken(token, DOMNamespace::kHTML);
            if IsVoidElement(&name) {
                self.site_.Pop();
            }
            return;
        }
        if self.fragment_context_.is_none() && name == "body" {
            self.EnsureHtml();
            self.EnsureImpliedHead();
            if self.body_.is_none() {
                if self.site_.HasInOpenElements("head") {
                    self.site_.PopUntil("head");
                }
                while self.site_.CurrentElement() != self.html_ {
                    self.site_.Pop();
                }
                // The render-blocking body notice is the frame Document's
                // (HTMLConstructionSite::InsertHTMLBodyElement).
                if !self.site_.BuildsDetachedDocument() {
                    self.site_.OwnerDocument().WillInsertBody();
                }
                self.body_ = Some(
                    self.site_
                        .InsertElementFromToken(token, DOMNamespace::kHTML),
                );
            } else {
                self.MergeAttributes(self.body_.expect("body element exists"), token);
            }
            self.head_closed_ = true;
            return;
        }
        if self.fragment_context_.is_none() && name == "frameset" && self.body_.is_none() {
            self.EnsureHtml();
            self.EnsureImpliedHead();
            if self.site_.HasInOpenElements("head") {
                self.site_.PopUntil("head");
            }
            while self.site_.CurrentElement() != self.html_ {
                self.site_.Pop();
            }
            self.head_closed_ = true;
            self.site_
                .InsertElementFromToken(token, DOMNamespace::kHTML);
            self.frameset_document_ = true;
            return;
        }

        if !in_template
            && self.fragment_context_.is_none()
            && !self.site_.HasInOpenElements("frameset")
        {
            self.EnsureBody();
        }
        let current = self.AdjustedCurrentElement();
        if current.is_some_and(|index| {
            let node = self.site_.OwnerDocument().Node(index);
            node.Namespace() != DOMNamespace::kHTML && !ProcessesStartTagAsHTML(node, &name)
        }) {
            if BreaksOutOfForeignContent(token, &name) {
                while let Some(index) = self.site_.CurrentElement() {
                    let node = self.site_.OwnerDocument().Node(index);
                    if node.Namespace() == DOMNamespace::kHTML
                        || IsHTMLIntegrationPoint(node)
                        || IsMathMLTextIntegrationPoint(node)
                    {
                        break;
                    }
                    self.site_.Pop();
                }
            } else {
                self.last_start_tag_was_html_ = false;
                let namespace = self
                    .site_
                    .OwnerDocument()
                    .Node(current.expect("current node"))
                    .Namespace();
                self.site_.InsertElementFromToken(token, namespace);
                if token.SelfClosing() || IsVoidElement(&name) {
                    self.site_.Pop();
                }
                return;
            }
        }
        let table_disposition = self.ProcessStartTagInTable(token, &name);
        if table_disposition == StartTagDisposition::kHandled {
            return;
        }
        // html_tree_builder.cc:1173-1185 ProcessStartTagForInBody: a
        // table-part start tag with no table context is a parse error and is
        // ignored (template contents take kInTemplateMode's table modes,
        // below).
        if !in_template
            && table_disposition == StartTagDisposition::kProcessInBody
            && IsOneOf(
                &name,
                &[
                    "caption", "col", "colgroup", "tbody", "tfoot", "thead", "th", "td", "tr",
                ],
            )
        {
            return;
        }
        let foster_parent = table_disposition == StartTagDisposition::kFosterParent;
        if self.ProcessSelectRelatedStartTag(&name) == StartTagDisposition::kHandled {
            return;
        }
        if name == "svg" || name == "math" {
            if foster_parent {
                self.ReconstructActiveFormattingElements(true);
            }
            let foster_insert = foster_parent && self.CurrentCausesFosterParenting();
            self.last_start_tag_was_html_ = false;
            let inserted = self.site_.InsertElementFromToken(
                token,
                if name == "svg" {
                    DOMNamespace::kSVG
                } else {
                    DOMNamespace::kMathML
                },
            );
            if foster_insert {
                self.site_.InsertAtFosterParent(inserted);
            }
            if token.SelfClosing() {
                self.site_.Pop();
            }
            return;
        }
        if name == "li" {
            self.ProcessCloseWhenNestedTag(&["li"]);
        }
        if name == "dt" || name == "dd" {
            self.ProcessCloseWhenNestedTag(&["dd", "dt"]);
        }
        // html_tree_builder.cc:977-990 (kA): an `a` still in the list of
        // active formatting elements after the last marker is closed by a
        // fake </a> (the adoption agency) and removed from both lists before
        // the new `a` is inserted.
        if name == "a" {
            if let Some(active_a_tag) = self.ClosestActiveFormattingElementWithName("a") {
                self.CallTheAdoptionAgency("a");
                if let Some(index) = self.FormattingIterator(active_a_tag) {
                    self.active_formatting_elements_.remove(index);
                }
                if self.site_.HasNodeInOpenElements(active_a_tag) {
                    self.site_.RemoveFromOpenElements(active_a_tag);
                }
            }
        }
        // html_tree_builder.cc:1007-1015 (kNobr).
        if name == "nobr" {
            self.ReconstructActiveFormattingElements(foster_parent);
            if self.HasInScope("nobr") {
                self.CallTheAdoptionAgency("nobr");
            }
        }
        if ClosesParagraph(&name) && self.HasInScope("p") {
            self.site_.PopUntil("p");
        }
        if IsOneOf(&name, &["h1", "h2", "h3", "h4", "h5", "h6"]) {
            for heading in ["h1", "h2", "h3", "h4", "h5", "h6"] {
                if self.HasInScope(heading) {
                    self.site_.PopUntil(heading);
                    break;
                }
            }
        }
        // html_tree_builder.cc ProcessStartTag (kTemplateContentsMode): a
        // <col> switches the template to kInColumnGroupMode, a <tr> to
        // kInTableBodyMode and a <td>/<th> to kInRowMode, each of which
        // inserts the element straight into the template contents: no
        // <colgroup>, <tbody> or <tr> is implied there.
        if name == "tr"
            && self
                .site_
                .CurrentElement()
                .is_some_and(|node| self.site_.OwnerDocument().Node(node).IsHTMLElement("table"))
        {
            self.site_
                .InsertElement("tbody".to_owned(), Vec::new(), DOMNamespace::kHTML);
        }
        if (name == "td" || name == "th")
            && self.site_.CurrentElement().is_some_and(|node| {
                IsOneOf(
                    self.site_.OwnerDocument().Node(node).Name(),
                    &["table", "tbody", "thead", "tfoot"],
                )
            })
        {
            if self
                .site_
                .CurrentElement()
                .is_some_and(|node| self.site_.OwnerDocument().Node(node).IsHTMLElement("table"))
            {
                self.site_
                    .InsertElement("tbody".to_owned(), Vec::new(), DOMNamespace::kHTML);
            }
            self.site_
                .InsertElement("tr".to_owned(), Vec::new(), DOMNamespace::kHTML);
        }

        if !StartsBlockElement(&name) {
            self.ReconstructActiveFormattingElements(foster_parent);
        }
        let foster_insert = foster_parent && self.CurrentCausesFosterParenting();
        let inserted = self
            .site_
            .InsertElementFromToken(token, DOMNamespace::kHTML);
        if foster_insert {
            self.site_.InsertAtFosterParent(inserted);
        }
        if IsFormattingElement(&name) {
            self.AddActiveFormattingElement(inserted);
        }
        if IsVoidElement(&name) {
            self.site_.Pop();
        }
    }

    // cpp: html/html_parser.cc:1008-1060
    fn ProcessEndTag(&mut self, token: &HTMLToken) {
        let name = BufferToUtf8(token.GetName());
        let initial_current = self.site_.CurrentElement();
        if name == "template"
            && initial_current.is_none_or(|current| {
                self.site_.OwnerDocument().Node(current).Namespace() == DOMNamespace::kHTML
            })
        {
            if !self.InsideTemplate() {
                return;
            }
            self.site_.PopUntil("template");
            self.ClearActiveFormattingThroughLastMarker();
            return;
        }
        if self.InsideTemplate() && IsOneOf(&name, &["html", "head", "body"]) {
            return;
        }
        if self.site_.CurrentElement().is_some_and(|current| {
            self.site_.OwnerDocument().Node(current).Namespace() != DOMNamespace::kHTML
        }) {
            if name == "br" || name == "p" {
                while let Some(current) = self.site_.CurrentElement() {
                    let node = self.site_.OwnerDocument().Node(current);
                    if node.Namespace() == DOMNamespace::kHTML
                        || IsHTMLIntegrationPoint(node)
                        || IsMathMLTextIntegrationPoint(node)
                    {
                        break;
                    }
                    self.site_.Pop();
                }
            } else {
                let open = self.site_.OpenElements().to_vec();
                for entry in open.into_iter().rev() {
                    let node = self.site_.OwnerDocument().Node(entry);
                    if node.Namespace() == DOMNamespace::kHTML {
                        break;
                    }
                    if LowerASCII(node.Name().to_owned()) == name {
                        self.site_.PopUntil(&name);
                        return;
                    }
                }
            }
        }
        if self.ProcessEndTagInTable(&name) {
            return;
        }
        if name == "select" {
            if self.HasInScope("select") {
                self.GenerateImpliedEndTags(None);
                self.site_.PopUntil("select");
            }
            return;
        }
        if IsOneOf(&name, &["option", "optgroup", "selectedcontent"]) {
            self.ProcessSelectContentEndTag(&name);
            return;
        }
        if name == "html" || name == "body" {
            return;
        }
        if IsFormattingElement(&name) {
            self.CallTheAdoptionAgency(&name);
            return;
        }
        if name == "head" {
            self.head_closed_ = true;
        }
        // html_tree_builder.cc:2282-2300: </li> closes only within list-item
        // scope; </li>, </dd> and </dt> generate implied end tags except
        // their own before popping.
        if name == "li" {
            if self.HasInListItemScope("li") {
                self.GenerateImpliedEndTags(Some("li"));
                self.site_.PopUntil("li");
            }
            return;
        }
        if name == "dd" || name == "dt" {
            if self.HasInScope(&name) {
                self.GenerateImpliedEndTags(Some(name.as_str()));
                self.site_.PopUntil(&name);
            }
            return;
        }
        if self.HasInScope(&name) {
            self.site_.PopUntil(&name);
        }
    }

    // cpp: html/html_parser.cc:1062-1105
    fn ProcessCharacters(&mut self, data: &[u16]) {
        if self.fragment_context_.is_none()
            && self.site_.CurrentElement().is_none()
            && data.iter().all(|c| matches!(*c, 9 | 10 | 12 | 13 | 32))
        {
            return;
        }
        if self.fragment_context_.is_none()
            && self.html_.is_none()
            && data.iter().all(|c| matches!(*c, 9 | 10 | 12 | 13 | 32))
        {
            return;
        }
        if self.fragment_context_.is_none()
            && !self.head_closed_
            && self.head_.is_none()
            && data.iter().all(|c| matches!(*c, 9 | 10 | 12 | 13 | 32))
        {
            return;
        }
        if self.site_.CurrentElement().is_some_and(|current| {
            IsOneOf(
                self.site_.OwnerDocument().Node(current).Name(),
                &["title", "style", "script", "noframes"],
            ) || (self.scripting_flag_
                && self
                    .site_
                    .OwnerDocument()
                    .Node(current)
                    .IsHTMLElement("noscript"))
        }) {
            self.site_.InsertTextUTF16(data);
            return;
        }
        // "In head" whitespace stays in the head insertion mode. In
        // particular, a newline following </script> must not synthesize the
        // body before later metadata and stylesheet links are parsed.
        if self.fragment_context_.is_none()
            && !self.head_closed_
            && data.iter().all(|c| matches!(*c, 9 | 10 | 12 | 13 | 32))
            && self.site_.CurrentElement().is_some_and(|current| {
                self.site_
                    .OwnerDocument()
                    .Node(current)
                    .IsHTMLElement("head")
            })
        {
            self.site_.InsertTextUTF16(data);
            return;
        }
        if self.frameset_document_ && data.iter().all(|c| matches!(*c, 9 | 10 | 12 | 13 | 32)) {
            return;
        }
        if self.fragment_context_.is_none()
            && self.body_.is_none()
            && self.site_.CurrentElement() == self.html_
            && data.iter().all(|c| matches!(*c, 9 | 10 | 12 | 13 | 32))
        {
            self.site_.InsertTextUTF16(data);
            return;
        }
        if !self.InsideTemplate() && self.fragment_context_.is_none() {
            self.EnsureBody();
        }
        let current = self.AdjustedCurrentElement();
        if current.is_some_and(|current| {
            let node = self.site_.OwnerDocument().Node(current);
            node.Namespace() != DOMNamespace::kHTML
                && !IsHTMLIntegrationPoint(node)
                && !IsMathMLTextIntegrationPoint(node)
        }) {
            self.site_.InsertTextUTF16(data);
            return;
        }
        let in_table_mode = current.is_some_and(|current| {
            IsOneOf(
                self.site_.OwnerDocument().Node(current).Name(),
                &["table", "tbody", "tfoot", "thead", "tr"],
            )
        });
        if in_table_mode && !data.iter().all(|c| matches!(*c, 9 | 10 | 12 | 13 | 32)) {
            if self.ReconstructActiveFormattingElements(true) {
                self.site_.InsertTextUTF16(data);
            } else {
                self.site_.InsertTextAtFosterParentUTF16(data);
            }
        } else {
            self.ReconstructActiveFormattingElements(false);
            self.site_.InsertTextUTF16(data);
        }
    }
}

// cpp: html/html_parser.cc:1121-1124
pub(crate) struct InertHTMLParserHost;

impl HTMLParserHost for InertHTMLParserHost {
    // The C++ inert host intentionally ignores parser-element events.
    fn HandleParserElement(&mut self, _event: ParserElementEvent<'_>) {}
}

/// Resident incremental parser state. Tokenizer, input insertion point and
/// tree-builder stacks survive each Pump; the DOM and host are borrowed only
/// during that call. Append accepts decoded text, FinishInput marks network
/// EOF, and Pump reports input/script waits without blocking the event loop.
/// Rendering readiness and script/resource scheduling belong to the caller.
pub struct HTMLDocumentParserState {
    decoder_: Option<crate::text_decoder::TextDecoder>,
    storage_: Option<HTMLDocumentParserContinuation>,
}
// cpp: html_document_parser.cc:97-99. The token budget for the first
// kNumYieldsWithDefaultBudget yields; afterwards the pump is unbounded by
// tokens.
const kNumYieldsWithDefaultBudget: u32 = 2;
// cpp: html_document_parser.cc:190-208 (desktop values). After
// kNumYieldsWithDefaultBudgetDefaultValue time-budget yields the parser
// switches from GetDefaultTimedBudget to kLongParserBudgetDefaultValue, "to
// allow a quick first contentful paint, followed by a larger rendering
// lifecycle that processes the remainder of the page" (cc:715-718).
const kNumYieldsWithDefaultTimedBudget: u32 = 6;
const kLongParserBudget: Duration = Duration::from_millis(500);

/// The yield bookkeeping of HTMLDocumentParserState (html_document_parser.h:
/// TimesYielded / MarkYield) that PumpTokenizer's budgets read.
#[derive(Clone, Copy, Default)]
struct HTMLDocumentParserTaskState {
    times_yielded: u32,
    // A parser-blocking script ran since the last pump; PumpTokenizer then
    // caps the pump at the default budgets (cc:748-756).
    resumed_after_script: bool,
}

struct HTMLDocumentParserContinuation {
    lifecycle: Rc<dom::document_parser_lifecycle::DocumentParserLifecycle>,
    document: dom::Node,
    tree: DocumentTreeBuilderState,
    input: SegmentedString,
    tokenizer: Pin<Box<HTMLTokenizer>>,
    input_finished: bool,
    finished: bool,
    current_script: Option<ParserScript>,
    preload_scanning: Option<ParserPreloadScanning>,
    synchronization_policy: ParserSynchronizationPolicy,
    task_runner_state: HTMLDocumentParserTaskState,
}
struct DocumentTreeBuilderState {
    open_elements: (Vec<usize>, ParserContentPolicy),
    html_: Option<usize>,
    head_: Option<usize>,
    body_: Option<usize>,
    active_formatting_elements_: Vec<Option<usize>>,
    head_closed_: bool,
    scripting_flag_: bool,
    frameset_document_: bool,
    last_start_tag_was_html_: bool,
    current_script_start_: Option<HTMLSourcePosition>,
    pending_script_: Option<ParserScript>,
    fragment_context_: Option<usize>,
    in_initial_insertion_mode_: bool,
    include_shadow_roots_: bool,
}
/// Scoped adapter for existing script tasks. Drop restores the continuation
/// even when a host callback unwinds, without extending any Rust lifetime.
struct ParserBorrow<'state, 'document> {
    state: &'state mut HTMLDocumentParserState,
    parser: Option<HTMLDocumentParser<'document>>,
}
impl Drop for ParserBorrow<'_, '_> {
    fn drop(&mut self) {
        self.state.storage_ = self
            .parser
            .take()
            .expect("borrowed parser exists")
            .Suspend()
            .storage_;
        // Script reentry has already detached the shared source base. Release
        // the original tokenizer/scanners/tree-builder references as the
        // exclusive suspended parser borrow returns, before any next pump.
        self.state.ObserveStoppedState();
    }
}

impl HTMLDocumentParserState {
    /// Create a resident parser for this document. Append receives decoded text;
    /// AppendBytes uses the incremental decoder at the parser input boundary.
    pub fn new(document: &mut PersistentDocument, host: &mut dyn HTMLParserHost) -> Self {
        HTMLDocumentParser::new(document, host).Suspend()
    }
    pub fn new_fragment(
        document: &mut PersistentDocument,
        host: &mut dyn HTMLParserHost,
        context: usize,
    ) -> Self {
        HTMLDocumentParser::new_fragment(document, host, context).Suspend()
    }
    pub fn SetSynchronizationPolicy(&mut self, policy: ParserSynchronizationPolicy) {
        let storage = self
            .storage_
            .as_mut()
            .expect("resident parser continuation");
        assert!(
            storage.input.IsEmpty() && !storage.input_finished && storage.current_script.is_none(),
            "select synchronization policy before parser input"
        );
        storage.synchronization_policy = policy;
    }
    pub fn SetTextEncoding(&mut self, label: &str) -> std::io::Result<()> {
        if self.decoder_.is_some() {
            return Err(std::io::Error::other(
                "parser text encoding already initialized",
            ));
        }
        self.decoder_ = Some(crate::text_decoder::TextDecoder::new_html(label)?);
        Ok(())
    }
    /// DecodedDataDocumentParser::AppendDecodedData carries this actual
    /// decoder selection to its Document; it is not the HTTP encoding label.
    pub fn CommitDecodedEncodingData(&self, document: &mut PersistentDocument) {
        assert_eq!(
            self.storage_
                .as_ref()
                .expect("parser continuation exists")
                .document,
            document.RootHandle(),
            "decoder metadata belongs to original Document"
        );
        if let Some(decoder) = &self.decoder_ {
            document.SetDocumentEncoding(decoder.Encoding());
        }
    }
    pub fn AppendBytes(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if self.decoder_.is_none() {
            self.SetTextEncoding("")?;
        }
        let text = self.decoder_.as_mut().unwrap().append(bytes, false)?;
        self.Append(&text);
        Ok(())
    }
    pub fn FinishBytes(&mut self) -> std::io::Result<()> {
        if let Some(decoder) = &mut self.decoder_ {
            let tail = decoder.append(&[], true)?;
            self.Append(&tail);
        }
        self.FinishInput();
        Ok(())
    }
    pub fn Append(&mut self, text: &str) {
        if self.ObserveStoppedState() {
            return;
        }
        let storage = self.storage_.as_mut().expect("parser continuation exists");
        let decoded = BlinkString::FromUtf8(text.as_bytes());
        AppendDecodedParserInput(&mut storage.input, storage.input_finished, &decoded);
        if let Some(scanning) = &mut storage.preload_scanning {
            if !scanning.stopped_for_csp {
                scanning.main.AppendDecoded(&decoded);
            }
        }
    }
    pub fn FinishInput(&mut self) {
        if self.ObserveStoppedState() {
            return;
        }
        let storage = self.storage_.as_mut().expect("parser continuation exists");
        FinishParserInput(&mut storage.input, &mut storage.input_finished);
        if let Some(scanning) = &mut storage.preload_scanning {
            scanning.main.FinishInput();
        }
    }
    pub fn Lifecycle(&self) -> Rc<dom::document_parser_lifecycle::DocumentParserLifecycle> {
        self.storage_
            .as_ref()
            .expect("parser continuation exists")
            .lifecycle
            .clone()
    }
    pub fn Detach(&mut self) {
        self.Lifecycle().Detach();
        self.ObserveStoppedState();
    }
    pub fn StopParsing(&mut self) {
        self.Lifecycle().StopParsing();
        self.ObserveStoppedState();
    }
    fn ObserveStoppedState(&mut self) -> bool {
        let storage = self.storage_.as_mut().expect("parser continuation exists");
        if !storage.lifecycle.IsStopped() {
            return false;
        }
        if storage.lifecycle.IsDetached() {
            storage.preload_scanning = None;
            storage.tokenizer.as_mut().Reset();
            storage.tree.open_elements.0.clear();
            storage.tree.active_formatting_elements_.clear();
            storage.tree.pending_script_ = None;
        }
        storage.lifecycle.SetWaitingForScripts(false);
        storage.current_script = None;
        true
    }
    /// Pump one bounded turn, releasing the DOM borrow before returning.
    pub fn Pump(
        &mut self,
        document: &mut PersistentDocument,
        host: &mut dyn HTMLParserHost,
        token_budget: usize,
    ) -> HTMLParserResult {
        self.WithParser(document, host, |parser| parser.Pump(token_budget))
    }
    /// Pump an asynchronous parser task until either its token or wall-time
    /// budget expires. Blink uses a 10 ms timed budget for the early parser
    /// yields so the event loop can service the next visual update.
    pub fn PumpWithTimeBudget(
        &mut self,
        document: &mut PersistentDocument,
        host: &mut dyn HTMLParserHost,
        token_budget: usize,
        time_budget: Duration,
    ) -> HTMLParserResult {
        self.WithParser(document, host, |parser| {
            parser.PumpWithTimeBudget(token_budget, time_budget)
        })
    }
    /// Temporarily attach existing parser/script adapters. The same DOM must
    /// be supplied each time; the continuation is restored on normal return
    /// and unwinding. No frame, resource wait or lifecycle event is implied.
    pub fn WithParser<R>(
        &mut self,
        document: &mut PersistentDocument,
        host: &mut dyn HTMLParserHost,
        task: impl FnOnce(&mut HTMLDocumentParser<'_>) -> R,
    ) -> R {
        assert_eq!(
            self.storage_
                .as_ref()
                .expect("parser continuation exists")
                .document,
            document.RootHandle(),
            "cannot resume HTML parsing in a different document"
        );
        // DecodedDataDocumentParser::AppendDecodedData commits the decoder's
        // actual selection before tokenizer/tree-builder work and script entry.
        self.CommitDecodedEncodingData(document);
        let continuation = HTMLDocumentParserState {
            decoder_: None,
            storage_: self.storage_.take(),
        };
        let parser = HTMLDocumentParser::Resume(document, host, continuation);
        let mut scope = ParserBorrow {
            state: self,
            parser: Some(parser),
        };
        task(scope.parser.as_mut().unwrap())
    }
    pub fn ResumeAfterScript(&mut self) {
        if self.ObserveStoppedState() {
            return;
        }
        let storage = self.storage_.as_mut().expect("parser continuation exists");
        if !storage.lifecycle.IsWaitingForScripts() {
            logic_error("HTML parser is not waiting for a script");
        }
        storage.lifecycle.SetWaitingForScripts(false);
        storage.current_script = None;
        // PumpTokenizer's kHaveTokensAfterScript (html_document_parser.cc:
        // 748-756): the next pump runs with the default budgets.
        storage.task_runner_state.resumed_after_script = true;
        if let Some(scanning) = &mut storage.preload_scanning {
            scanning.EndInsertion();
        }
    }
    pub fn InsertFromScript(&mut self, text: &str) {
        if self.ObserveStoppedState() {
            return;
        }
        let storage = self.storage_.as_mut().expect("parser continuation exists");
        InsertParserInput(
            &mut storage.input,
            storage.lifecycle.IsWaitingForScripts(),
            text,
        );
        if let Some(scanning) = &mut storage.preload_scanning {
            scanning.Insert(&BlinkString::FromUtf8(text.as_bytes()));
        }
    }
    /// Configure before the first network input. Fragment parsers cannot
    /// speculate document resources. The native parser and scanner use the same
    /// scripting option, including the conditional noscript tokenizer state.
    pub fn EnablePreloadScanning(&mut self, scripting: bool) {
        let storage = self.storage_.as_mut().expect("parser continuation exists");
        assert!(
            storage.tree.fragment_context_.is_none(),
            "fragment preload scanning is unsupported"
        );
        assert!(
            storage.input.IsEmpty()
                && storage.input.NumberOfCharactersConsumed() == 0
                && !storage.input_finished,
            "enable scanning before first parser input"
        );
        storage.tree.scripting_flag_ = scripting;
        let owner = storage.tokenizer.allocator().clone();
        storage.tokenizer = HTMLTokenizer::new_in(HTMLParserOptions {
            scripting_flag: scripting,
            ..HTMLParserOptions::default()
        }, owner.clone());
        storage.preload_scanning = Some(ParserPreloadScanning::new(scripting, owner));
    }
    pub fn ScanPreloads(&mut self, token_budget: usize) -> PreloadScanResult {
        if self.ObserveStoppedState() {
            return PreloadScanResult {
                finished: true,
                ..Default::default()
            };
        }
        self.storage_
            .as_mut()
            .expect("parser continuation exists")
            .preload_scanning
            .as_mut()
            .map_or_else(PreloadScanResult::default, |scanning| {
                scanning.Scan(token_budget)
            })
    }
    pub fn DisablePreloadScanning(&mut self) {
        self.storage_
            .as_mut()
            .expect("parser continuation exists")
            .preload_scanning = None;
    }
    /// Read-only input extent, used to invalidate diagnostic-only observations
    /// when a scoped script adapter inserts input at the parser insertion point.
    pub fn BufferedInputCharacters(&self) -> usize {
        self.storage_
            .as_ref()
            .expect("parser continuation exists")
            .input
            .length() as usize
    }
    pub fn IsPaused(&self) -> bool {
        !self.Lifecycle().IsStopped()
            && self
                .storage_
                .as_ref()
                .expect("parser continuation exists")
                .lifecycle
                .IsWaitingForScripts()
    }
    pub fn IsFinished(&self) -> bool {
        self.Lifecycle().IsStopped()
            || self
                .storage_
                .as_ref()
                .expect("parser continuation exists")
                .finished
    }
}

fn AppendParserInput(input: &mut SegmentedString, finished: bool, html: &[u8]) {
    if finished {
        logic_error("cannot append HTML after FinishInput");
    }
    AppendDecodedParserInput(input, finished, &BlinkString::FromUtf8(html));
}
fn AppendDecodedParserInput(input: &mut SegmentedString, finished: bool, html: &BlinkString) {
    if finished {
        logic_error("cannot append HTML after FinishInput");
    }
    if !html.empty() {
        input.Append(&SegmentedString::from_string(html));
    }
}
fn FinishParserInput(input: &mut SegmentedString, finished: &mut bool) {
    if *finished {
        logic_error("FinishInput may only be called once");
    }
    input.Append(&SegmentedString::from_string(&BlinkString::from_utf16(&[
        0,
    ])));
    input.Close();
    *finished = true;
}
fn InsertParserInput(input: &mut SegmentedString, waiting_for_script: bool, html: &str) {
    if !waiting_for_script {
        logic_error("script insertion requires a paused HTML parser");
    }
    if !html.is_empty() {
        let mut inserted = SegmentedString::from_string(&BlinkString::FromUtf8(html.as_bytes()));
        inserted.SetExcludeLineNumbers();
        input.Prepend(&inserted, PrependType::kNewInput);
    }
}

// cpp: html/html_parser.cc:1129-1141
struct HTMLDocumentParserStorage<'a> {
    lifecycle: Rc<dom::document_parser_lifecycle::DocumentParserLifecycle>,
    tree_builder: DocumentTreeBuilder<'a>,
    input: SegmentedString,
    tokenizer: Pin<Box<HTMLTokenizer>>,
    input_finished: bool,
    finished: bool,
    current_script: Option<ParserScript>,
    preload_scanning: Option<ParserPreloadScanning>,
    synchronization_policy: ParserSynchronizationPolicy,
    task_runner_state: HTMLDocumentParserTaskState,
}

impl<'a> HTMLDocumentParserStorage<'a> {
    // cpp: html/html_parser.cc:1130-1132
    fn new(
        document: &'a mut PersistentDocument,
        host: &'a mut dyn HTMLParserHost,
        fragment_context: Option<usize>,
    ) -> Self {
        Self::WithDocumentNode(document, host, fragment_context, None)
    }

    /// The parser of the Document node `document_node` when it is not the
    /// arena's frame Document (a DOMParser Document): its lifecycle names
    /// that Document and is not installed as the frame Document's parser.
    fn WithDocumentNode(
        document: &'a mut PersistentDocument,
        host: &'a mut dyn HTMLParserHost,
        fragment_context: Option<usize>,
        document_node: Option<usize>,
    ) -> Self {
        let lifecycle = dom::document_parser_lifecycle::DocumentParserLifecycle::new(
            document_node.map_or_else(|| document.RootHandle(), |node| document.NodeHandle(node)),
        );
        if fragment_context.is_none() && document_node.is_none() {
            document.InstallDocumentParser(lifecycle.clone());
        }
        let input = SegmentedString::default();
        lifecycle.BindSourceLine(input.CurrentLineHandle());
        // cpp: html_document_parser.cc:359-362: the document parser includes
        // declarative shadow roots unless its Document denies them;
        // html_document_parser.cc:380-384: the fragment parser only when the
        // fragment's Document allows them.
        let include_shadow_roots = match fragment_context {
            None => {
                let target = document_node.unwrap_or_else(|| document.Root());
                document.GetDeclarativeShadowRootAllowState(document.NodeDocumentHandle(target))
                    != DeclarativeShadowRootAllowState::kDeny
            }
            Some(context) => document
                .Node(context)
                .OwnerDocumentNode()
                .is_some_and(|owner| {
                    document.GetDeclarativeShadowRootAllowState(owner)
                        == DeclarativeShadowRootAllowState::kAllow
                }),
        };
        let tokenizer = HTMLTokenizer::new_in(
            HTMLParserOptions::default(), document.HTMLParserAllocator().clone(),
        );
        let mut tree_builder = DocumentTreeBuilder::new(document, host, fragment_context);
        tree_builder.include_shadow_roots_ = include_shadow_roots;
        if let Some(node) = document_node {
            tree_builder.site_.SetDocumentNode(node);
        }
        Self {
            lifecycle,
            tree_builder,
            input,
            tokenizer,
            input_finished: false,
            finished: false,
            current_script: None,
            preload_scanning: None,
            synchronization_policy: ParserSynchronizationPolicy::AllowDeferredParsing,
            task_runner_state: HTMLDocumentParserTaskState::default(),
        }
    }
}

// cpp: html/html_parser.h:48-70
// cpp: html/html_parser.cc:1143-1158
pub struct HTMLDocumentParser<'a> {
    storage_: Box<HTMLDocumentParserStorage<'a>>,
}

impl<'a> HTMLDocumentParser<'a> {
    /// Release the DOM and host borrows while retaining the exact parser state.
    fn Suspend(self) -> HTMLDocumentParserState {
        let document = self
            .storage_
            .tree_builder
            .site_
            .OwnerDocument()
            .RootHandle();
        let HTMLDocumentParserStorage {
            lifecycle,
            tree_builder,
            input,
            tokenizer,
            input_finished,
            finished,
            current_script,
            preload_scanning,
            synchronization_policy,
            task_runner_state,
        } = *self.storage_;
        let DocumentTreeBuilder {
            site_,
            html_,
            head_,
            body_,
            active_formatting_elements_,
            head_closed_,
            scripting_flag_,
            frameset_document_,
            last_start_tag_was_html_,
            current_script_start_,
            pending_script_,
            fragment_context_,
            in_initial_insertion_mode_,
            include_shadow_roots_,
        } = tree_builder;
        HTMLDocumentParserState {
            decoder_: None,
            storage_: Some(HTMLDocumentParserContinuation {
                lifecycle,
                document,
                tree: DocumentTreeBuilderState {
                    open_elements: site_.IntoOpenElements(),
                    html_,
                    head_,
                    body_,
                    active_formatting_elements_,
                    head_closed_,
                    scripting_flag_,
                    frameset_document_,
                    last_start_tag_was_html_,
                    current_script_start_,
                    pending_script_,
                    fragment_context_,
                    in_initial_insertion_mode_,
                    include_shadow_roots_,
                },
                input,
                tokenizer,
                input_finished,
                finished,
                current_script,
                preload_scanning,
                synchronization_policy,
                task_runner_state,
            }),
        }
    }
    /// Reattach exclusively to the same document; parser node indices must
    /// never be interpreted in a different arena.
    fn Resume(
        document: &'a mut PersistentDocument,
        host: &'a mut dyn HTMLParserHost,
        mut state: HTMLDocumentParserState,
    ) -> Self {
        let state = state.storage_.take().expect("parser continuation exists");
        assert_eq!(
            state.document,
            document.RootHandle(),
            "cannot resume HTML parsing in a different document"
        );
        let HTMLDocumentParserContinuation {
            lifecycle,
            document: _,
            tree,
            input,
            tokenizer,
            input_finished,
            finished,
            current_script,
            preload_scanning,
            synchronization_policy,
            task_runner_state,
        } = state;
        let DocumentTreeBuilderState {
            open_elements,
            html_,
            head_,
            body_,
            active_formatting_elements_,
            head_closed_,
            scripting_flag_,
            frameset_document_,
            last_start_tag_was_html_,
            current_script_start_,
            pending_script_,
            fragment_context_,
            in_initial_insertion_mode_,
            include_shadow_roots_,
        } = tree;
        Self {
            storage_: Box::new(HTMLDocumentParserStorage {
                lifecycle,
                tree_builder: DocumentTreeBuilder {
                    site_: HTMLConstructionSite::Resume(
                        document,
                        host,
                        open_elements.0,
                        open_elements.1,
                    ),
                    html_,
                    head_,
                    body_,
                    active_formatting_elements_,
                    head_closed_,
                    scripting_flag_,
                    frameset_document_,
                    last_start_tag_was_html_,
                    current_script_start_,
                    pending_script_,
                    fragment_context_,
                    in_initial_insertion_mode_,
                    include_shadow_roots_,
                },
                input,
                tokenizer,
                input_finished,
                finished,
                current_script,
                preload_scanning,
                synchronization_policy,
                task_runner_state,
            }),
        }
    }

    // cpp: html/html_parser.cc:1143-1148
    pub fn new(document: &'a mut PersistentDocument, host: &'a mut dyn HTMLParserHost) -> Self {
        foundation::InitStringStatics();
        Self {
            storage_: Box::new(HTMLDocumentParserStorage::new(document, host, None)),
        }
    }

    // cpp: html/html_parser.cc:1150-1155
    pub fn new_fragment(
        document: &'a mut PersistentDocument,
        host: &'a mut dyn HTMLParserHost,
        fragment_context: usize,
    ) -> Self {
        foundation::InitStringStatics();
        Self {
            storage_: Box::new(HTMLDocumentParserStorage::new(
                document,
                host,
                Some(fragment_context),
            )),
        }
    }

    pub fn new_fragment_with_root(
        document: &'a mut PersistentDocument,
        host: &'a mut dyn HTMLParserHost,
        fragment_root: usize,
        context: usize,
        policy: ParserContentPolicy,
        scripting_flag: bool,
    ) -> Self {
        let mut parser = Self::new_fragment(document, host, context);
        parser
            .storage_
            .tree_builder
            .site_
            .open_elements_for_fragment(fragment_root);
        parser.SetFragmentContentPolicy(policy, scripting_flag);
        let context = parser
            .storage_
            .tree_builder
            .site_
            .OwnerDocument()
            .Node(context);
        if context.Namespace() == DOMNamespace::kHTML {
            let tag = LookupHtmlTag(context.NameUTF16());
            parser.storage_.tokenizer.as_mut().UpdateStateForTag(tag);
        }
        parser
    }

    pub fn SetFragmentContentPolicy(&mut self, policy: ParserContentPolicy, scripting_flag: bool) {
        assert!(self.storage_.tree_builder.fragment_context_.is_some());
        self.storage_
            .tree_builder
            .site_
            .SetParserContentPolicy(policy);
        self.storage_.tree_builder.scripting_flag_ = scripting_flag;
        // Fragment parsing has no preload scanner or script execution host.
        assert!(self.storage_.input.IsEmpty());
        let owner = self.storage_.tokenizer.allocator().clone();
        self.storage_.tokenizer = HTMLTokenizer::new_in(HTMLParserOptions {
            scripting_flag,
            ..HTMLParserOptions::default()
        }, owner);
    }
    pub fn AppendUTF16(&mut self, html: &[u16]) {
        if self.storage_.lifecycle.IsStopped() {
            return;
        }
        AppendDecodedParserInput(
            &mut self.storage_.input,
            self.storage_.input_finished,
            &BlinkString::from_utf16(html),
        );
    }

    // cpp: html/html_parser.h:55-56
    // cpp: html/html_parser.cc:1160-1167
    pub fn Append(&mut self, html: &str) {
        self.AppendBytes(html.as_bytes());
    }

    // std::string_view in the source can contain malformed UTF-8; BlinkString
    // performs the conversion from bytes after the parser receives the input.
    pub fn AppendBytes(&mut self, html: &[u8]) {
        if self.storage_.lifecycle.IsStopped() {
            return;
        }
        let decoded = BlinkString::FromUtf8(html);
        AppendDecodedParserInput(
            &mut self.storage_.input,
            self.storage_.input_finished,
            &decoded,
        );
        if let Some(scanning) = &mut self.storage_.preload_scanning {
            if !scanning.stopped_for_csp {
                scanning.main.AppendDecoded(&decoded);
            }
        }
    }

    // cpp: html/html_parser.h:56
    // cpp: html/html_parser.cc:1169-1177
    pub fn FinishInput(&mut self) {
        if self.storage_.lifecycle.IsStopped() {
            return;
        }
        FinishParserInput(&mut self.storage_.input, &mut self.storage_.input_finished);
        if let Some(scanning) = &mut self.storage_.preload_scanning {
            scanning.main.FinishInput();
        }
    }

    // cpp: html/html_parser.h:57
    // cpp: html/html_parser.cc:1179-1223
    // CurrentLine/CurrentColumn retain their source calls; those
    // SegmentedString methods await foundation::OrdinalNumber.
    pub fn Pump(&mut self, token_budget: usize) -> HTMLParserResult {
        self.PumpBounded(token_budget, None)
    }

    pub fn PumpWithTimeBudget(
        &mut self,
        token_budget: usize,
        time_budget: Duration,
    ) -> HTMLParserResult {
        self.PumpBounded(token_budget, Some(time_budget))
    }

    fn PumpBounded(
        &mut self,
        token_budget: usize,
        time_budget: Option<Duration>,
    ) -> HTMLParserResult {
        let (token_budget, time_budget) = if self.storage_.synchronization_policy
            == ParserSynchronizationPolicy::ForceSynchronousParsing
        {
            (usize::MAX, None)
        } else {
            (token_budget, time_budget)
        };
        let storage = &mut self.storage_;
        if storage.lifecycle.IsStopped() {
            storage.lifecycle.SetWaitingForScripts(false);
            storage.current_script = None;
            if storage.lifecycle.IsDetached() {
                storage.preload_scanning = None;
                storage.tokenizer.as_mut().Reset();
            }
            return HTMLParserResult {
                status: HTMLParserStatus::kFinished,
                script: None,
            };
        }
        if storage.finished {
            return HTMLParserResult {
                status: HTMLParserStatus::kFinished,
                script: None,
            };
        }
        if storage.lifecycle.IsWaitingForScripts() {
            return HTMLParserResult {
                status: HTMLParserStatus::kWaitingForScript,
                script: storage.current_script,
            };
        }
        if token_budget == 0 {
            invalid_argument("HTML parser token budget must be positive");
        }
        if storage.input.IsEmpty() && !storage.input_finished {
            return HTMLParserResult {
                status: HTMLParserStatus::kNeedMoreInput,
                script: None,
            };
        }

        // inspector_trace_events.cc:245. Record one tokenizer pump, including
        // its early returns. Parser input lines are zero based in trace events.
        let mut trace = browser_tracing::span(browser_tracing::timeline::TIMELINE, "ParseHTML");
        let start_line = storage.input.CurrentLine().OneBasedInt() - 1;
        let result = self.PumpTokenizer(token_budget, time_budget);
        trace.set_args(&|| {
            let storage = &self.storage_;
            browser_tracing::timeline::json!({
                "beginData":{"frame":browser_tracing::timeline::frame().id.to_string(),
                    "url":storage.tree_builder.site_.OwnerDocument().DocumentURL(), "startLine":start_line},
                "endData":{"endLine":storage.input.CurrentLine().OneBasedInt() - 1}
            })
        });
        result
    }

    fn PumpTokenizer(&mut self, token_budget: usize, time_budget: Option<Duration>) -> HTMLParserResult {
        let storage = &mut self.storage_;
        // cpp: HTMLDocumentParser::PumpTokenizer (html_document_parser.cc:
        // 715-756). A deferred parser starts with the default budgets; once it
        // has yielded more than kNumYieldsWithDefaultBudget times the token
        // budget is unbounded, and after kNumYieldsWithDefaultTimedBudget
        // yields the time budget is kLongParserBudget, so a large document
        // parses in a few long chunks between rendering lifecycles instead of
        // one rendering update per 10 ms of parsing. Right after a
        // parser-blocking script in the body the pump falls back to the
        // default budgets.
        let (token_budget, time_budget) = match time_budget {
            Some(default_budget) => {
                let resumed_after_script =
                    std::mem::take(&mut storage.task_runner_state.resumed_after_script)
                        && storage.tree_builder.body_.is_some();
                let times_yielded = storage.task_runner_state.times_yielded;
                let token_budget =
                    if resumed_after_script || times_yielded <= kNumYieldsWithDefaultBudget {
                        token_budget
                    } else {
                        usize::MAX
                    };
                let time_budget =
                    if resumed_after_script || times_yielded <= kNumYieldsWithDefaultTimedBudget {
                        default_budget
                    } else {
                        kLongParserBudget.max(default_budget)
                    };
                (token_budget, Some(time_budget))
            }
            None => (token_budget, None),
        };
        let started = Instant::now();
        let mut processed = 0;
        while processed < token_budget {
            let token_position = HTMLSourcePosition {
                line: storage.input.CurrentLine().OneBasedInt() as u32,
                column: storage.input.CurrentColumn().OneBasedInt() as u32,
            };
            let Some(token) = storage.tokenizer.as_mut().NextToken(&mut storage.input) else {
                return HTMLParserResult {
                    status: HTMLParserStatus::kNeedMoreInput,
                    script: None,
                };
            };

            let eof = token.GetType() == TokenType::kEndOfFile;
            storage.tree_builder.Process(token, token_position);
            if storage.lifecycle.IsStopped() {
                storage.lifecycle.SetWaitingForScripts(false);
                storage.current_script = None;
                return HTMLParserResult {
                    status: HTMLParserStatus::kFinished,
                    script: None,
                };
            }
            let speculative_tag = if token.GetType() == TokenType::kStartTag
                && storage.tree_builder.LastStartTagWasHTML()
                && !token.GetName().IsEmpty()
            {
                Some(LookupHtmlTag(token.GetName().as_slice()))
            } else {
                None
            };
            if let Some(tag) = speculative_tag {
                storage.tokenizer.as_mut().UpdateStateForTag(tag);
            }
            storage.tokenizer.as_mut().ClearToken();
            processed += 1;

            if let Some(script) = storage.tree_builder.TakePendingScript() {
                storage.lifecycle.SetWaitingForScripts(true);
                storage.current_script = Some(script);
                return HTMLParserResult {
                    status: HTMLParserStatus::kWaitingForScript,
                    script: Some(script),
                };
            }
            if eof {
                storage.tree_builder.Finish();
                storage.finished = true;
                if storage.lifecycle.IsParsing() {
                    storage.lifecycle.PrepareToStopParsing();
                }
                return HTMLParserResult {
                    status: HTMLParserStatus::kFinished,
                    script: None,
                };
            }
            // Like HTMLDocumentParser::PumpTokenizer, finish the head before
            // yielding so preload and render-blocking resource discovery is
            // not delayed. Once a body exists, a visual update may paint the
            // DOM accumulated by this parser task while its continuation is
            // queued independently.
            if storage.tree_builder.body_.is_some()
                && time_budget.is_some_and(|budget| started.elapsed() >= budget)
            {
                // HTMLDocumentParserState::MarkYield (cc:847-849).
                storage.task_runner_state.times_yielded += 1;
                return HTMLParserResult {
                    status: HTMLParserStatus::kYielded,
                    script: None,
                };
            }
        }
        // The token budget ran out: Chromium's token-budget yield
        // (HTMLParserYieldAndDelayOftenForTesting, cc:784-786) is marked as a
        // yield too. A synchronous pump without a time budget is not a
        // deferred parser yield.
        if time_budget.is_some() {
            storage.task_runner_state.times_yielded += 1;
        }
        HTMLParserResult {
            status: HTMLParserStatus::kYielded,
            script: None,
        }
    }

    // cpp: html/html_parser.h:58
    // cpp: html/html_parser.cc:1225-1230
    pub fn ResumeAfterScript(&mut self) {
        if self.storage_.lifecycle.IsStopped() {
            return;
        }
        if !self.storage_.lifecycle.IsWaitingForScripts() {
            logic_error("HTML parser is not waiting for a script");
        }
        self.storage_.lifecycle.SetWaitingForScripts(false);
        self.storage_.current_script = None;
        // PumpTokenizer's kHaveTokensAfterScript (cc:748-756).
        self.storage_.task_runner_state.resumed_after_script = true;
        if let Some(scanning) = &mut self.storage_.preload_scanning {
            scanning.EndInsertion();
        }
    }

    // Borrow the paused parser's persistent DOM for a synchronous script task.
    // The caller must return the same Document arena before calling Pump again.
    // Rust's exclusive reborrow enforces that no parser method can run inside
    // this callback, matching the source parser's script pause boundary.
    pub fn WithPausedDocument<R>(&mut self, task: impl FnOnce(&mut PersistentDocument) -> R) -> R {
        if !self.storage_.lifecycle.IsWaitingForScripts() {
            logic_error("HTML parser is not waiting for a script");
        }
        let _script_scope = self.storage_.lifecycle.EnterExecutingScript();
        self.WithDocument(task)
    }

    // A Page may run an async task between Pump calls, including while the
    // parser needs more input. An exclusive reborrow permits that source access
    // without retaining aliases to the arena during tokenizer/tree work.
    pub fn WithDocument<R>(&mut self, task: impl FnOnce(&mut PersistentDocument) -> R) -> R {
        task(self.storage_.tree_builder.site_.OwnerDocumentMut())
    }

    // cpp: html/html_parser.h:59
    // cpp: html/html_parser.cc:1232-1241
    pub fn InsertFromScript(&mut self, html: &str) {
        if self.storage_.lifecycle.IsStopped() {
            return;
        }
        InsertParserInput(
            &mut self.storage_.input,
            self.storage_.lifecycle.IsWaitingForScripts(),
            html,
        );
        if let Some(scanning) = &mut self.storage_.preload_scanning {
            scanning.Insert(&BlinkString::FromUtf8(html.as_bytes()));
        }
    }

    // cpp: html/html_parser.h:61
    // cpp: html/html_parser.cc:1243-1245
    pub fn IsPaused(&self) -> bool {
        !self.storage_.lifecycle.IsStopped() && self.storage_.lifecycle.IsWaitingForScripts()
    }

    // cpp: html/html_parser.h:62
    // cpp: html/html_parser.cc:1247-1249
    pub fn IsFinished(&self) -> bool {
        self.storage_.lifecycle.IsStopped() || self.storage_.finished
    }
}

// cpp: html/html_parser.h:75-77
// cpp: html/html_parser.cc:1251-1263
pub fn ParseHTML(html: &str) -> DOM {
    ParseHTMLBytes(html.as_bytes())
}

// cpp: html/html_parser.h:75-77
// cpp: html/html_parser.cc:1251-1263
pub fn ParseHTMLBytes(html: &[u8]) -> DOM {
    let mut owner = DOM::new();
    let mut host = InertHTMLParserHost;
    {
        let mut parser = HTMLDocumentParser::new(owner.GetDocumentMut(), &mut host);
        parser.AppendBytes(html);
        parser.FinishInput();
        while !parser.IsFinished() {
            let result = parser.Pump(usize::MAX);
            if result.status == HTMLParserStatus::kWaitingForScript {
                parser.ResumeAfterScript();
            }
        }
    }
    owner
}

/// Document::SetContent (document.cc:1957-1976: open(), the parser's
/// Append(content), close()) for the HTML Document node `target` of this
/// arena, a Document without a browsing context: DOMParser::
/// ParseFromStringWithoutTrustedTypes's text/html Document (dom_parser.cc:
/// 37-45 -> Document::SetContentFromDOMParser's full-parser path,
/// document.cc:1978-2024). The tree is built into `target`, not the frame
/// Document. Its scripts never run (no ScriptRunner serves a Document
/// without a Window): the parser resumes at once after each one.
pub fn ParseHTMLIntoDocument(document: &mut PersistentDocument, target: usize, html: &[u16]) {
    foundation::InitStringStatics();
    let mut host = InertHTMLParserHost;
    let mut parser = HTMLDocumentParser {
        storage_: Box::new(HTMLDocumentParserStorage::WithDocumentNode(
            document,
            &mut host,
            None,
            Some(target),
        )),
    };
    parser.AppendUTF16(html);
    parser.FinishInput();
    while !parser.IsFinished() {
        let result = parser.Pump(usize::MAX);
        if result.status == HTMLParserStatus::kWaitingForScript {
            parser.ResumeAfterScript();
        }
    }
}

// cpp: html/html_parser.h:79-82
// cpp: html/html_parser.cc:1265-1285
// DOMNode& identity maps to an arena index. Its owner handle retains the
// document-arena identity even when the context belongs to another arena.
pub fn ParseHTMLFragment(
    document: &mut PersistentDocument,
    context: &DOMNode,
    html: &str,
) -> usize {
    ParseHTMLFragmentWithDeclarativeShadowRoots(
        document,
        context,
        html,
        ParseDeclarativeShadowRoots::kDontParse,
    )
}

/// FragmentParserConfig::ParseDeclarativeShadowRoots (fragment_parser.h):
/// innerHTML / outerHTML / insertAdjacentHTML / createContextualFragment
/// pass kDontParse; setHTMLUnsafe (Element and ShadowRoot) passes kParse
/// (element.cc:9693-9697,14017-14025; shadow_root.cc:160-201).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseDeclarativeShadowRoots {
    kDontParse,
    kParse,
}

/// ParseHTMLFragmentInternal (fragment_parser.cc:48-81): the fragment's
/// Document records whether this parse includes declarative shadow roots
/// (Document::setAllowDeclarativeShadowRoots), which the fragment parser
/// then reads (html_document_parser.cc:380-384).
pub fn ParseHTMLFragmentWithDeclarativeShadowRoots(
    document: &mut PersistentDocument,
    context: &DOMNode,
    html: &str,
    parse_declarative_shadows: ParseDeclarativeShadowRoots,
) -> usize {
    // Existing embedders may supply a context from a foreign arena. Retain
    // only its parser context element there; same-arena production calls use
    // the original node and never make a synthetic context.
    let context_index = document
        .FindNodeById(context.Id())
        .filter(|index| document.Node(*index).OwnerDocumentNode() == context.OwnerDocumentNode())
        .unwrap_or_else(|| {
            let index = document.CreateElement(
                context.Namespace(),
                context.Name().to_owned(),
                context.Attributes().to_vec(),
            );
            if let Some(owner) = context.OwnerDocumentNode() {
                document.AdoptNodeByHandle(index, owner);
            }
            index
        });
    // cpp: fragment_parser.cc:79-81.
    if let Some(owner) = document.Node(context_index).OwnerDocumentNode() {
        document.setAllowDeclarativeShadowRoots(
            owner,
            parse_declarative_shadows == ParseDeclarativeShadowRoots::kParse,
        );
    }
    ParseHTMLFragmentUTF16WithPolicy(
        document,
        context_index,
        &html.encode_utf16().collect::<Vec<_>>(),
        ParserContentPolicy::AllowScriptingContent,
        false,
    )
}

/// HTMLDocumentParser::ParseDocumentFragment / HTMLTreeBuilder cc:390–420.
/// Borrow the real context; insert directly into the native fragment root.
pub fn ParseHTMLFragmentUTF16WithPolicy(
    document: &mut PersistentDocument,
    context: usize,
    html: &[u16],
    policy: ParserContentPolicy,
    scripting_flag: bool,
) -> usize {
    let mut host = InertHTMLParserHost;
    ParseHTMLFragmentUTF16WithPolicyAndHost(
        document,
        context,
        html,
        policy,
        scripting_flag,
        &mut host,
    )
}

pub fn ParseHTMLFragmentUTF16WithPolicyAndHost(
    document: &mut PersistentDocument,
    context: usize,
    html: &[u16],
    policy: ParserContentPolicy,
    scripting_flag: bool,
    host: &mut dyn HTMLParserHost,
) -> usize {
    // fragment_parser.cc:73-78: the fragment belongs to the context's
    // Document, or to its template document when the context is a template
    // (template.innerHTML parses straight into inert nodes, so no custom
    // element constructor runs for them).
    let fragment = document.CreateDocumentFragment();
    if let Some(owner) = document.Node(context).OwnerDocumentNode() {
        let owner = if document.Node(context).IsElement("template", DOMNamespace::kHTML) {
            document.EnsureTemplateDocumentHandle(owner)
        } else {
            owner
        };
        document.AdoptNodeByHandle(fragment, owner);
    }
    {
        let mut parser = HTMLDocumentParser::new_fragment_with_root(
            document,
            host,
            fragment,
            context,
            policy,
            scripting_flag,
        );
        parser.AppendUTF16(html);
        parser.FinishInput();
        while !parser.IsFinished() {
            let result = parser.Pump(usize::MAX);
            if result.status == HTMLParserStatus::kWaitingForScript {
                parser.ResumeAfterScript();
            }
        }
    }
    fragment
}
