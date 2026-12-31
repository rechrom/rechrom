// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! DOMParser's Document construction (Chromium core/xml/dom_parser.cc:34-61,
//! core/dom/document.cc:1957-2024 SetContent / SetContentFromDOMParser,
//! core/xml/parser/xml_errors.cc:117-215 at 6c1d401f). The new Document is a
//! Document node of the calling Window's arena with no browsing context; the
//! HTML or XML parser builds its tree into it, and its scripts never run.
#![allow(non_snake_case)]
use dom::{
    dom_mutation::{DOMMutation, DOMMutationError},
    error::{DOMException, DOMExceptionKind},
    persistent_document::{DOMAttribute, DOMDocumentType, DOMNamespace, PersistentDocument},
};
use html::document::InertHTMLParserHost;
pub use html::HTMLDocumentParserEngine;
use parser_contracts::{HTMLParserStatus, IDOMParserEngine};
pub use parser_contracts::{IHTMLDocumentParserEngine, IXMLParserEngine, ScriptableDocumentParser};
use std::time::Duration;
pub use xml_parser::XMLParserEngine;
use xml_parser::XML_PARSER;

const XHTML_NAMESPACE: &str = "http://www.w3.org/1999/xhtml";

pub struct DOMParserEngine {
    html: Box<dyn IHTMLDocumentParserEngine>,
    xml: Option<Box<dyn IXMLParserEngine>>,
}

impl DOMParserEngine {
    pub fn new(
        html: Box<dyn IHTMLDocumentParserEngine>,
        xml: Option<Box<dyn IXMLParserEngine>>,
    ) -> Self {
        Self { html, xml }
    }
}

impl Default for DOMParserEngine {
    fn default() -> Self {
        Self::new(
            Box::new(HTMLDocumentParserEngine),
            XML_PARSER.map(|engine| Box::new(engine) as Box<dyn IXMLParserEngine>),
        )
    }
}

impl IDOMParserEngine for DOMParserEngine {
    fn ParseFromString(
        &self,
        document: &mut PersistentDocument,
        mutation: &DOMMutation,
    ) -> Result<dom::Node, DOMMutationError> {
        let mime_type = mutation.name.as_str();
        if !dom::dom_mutation::DOM_PARSER_SUPPORTED_TYPES.contains(&mime_type)
            || mutation.child_node_id != document.NextNodeId()
        {
            return Err(DOMException {
                kind: DOMExceptionKind::InvalidArgument,
                message: "invalid DOMParser document mutation",
            });
        }
        // DocumentInit::ComputeDocumentType. Resolve availability before
        // consuming the ID reserved by the Window or resource client.
        let kind = mutation.ParsedDocumentType();
        let xml = if kind == DOMDocumentType::kHTML {
            None
        } else {
            Some(self.xml.as_deref().ok_or(DOMException {
                kind: DOMExceptionKind::NotSupportedError,
                message: "XML parsing unavailable",
            })?)
        };
        let created = document.CreateXMLDocument(kind);
        // DOMParser::ParseFromStringWithoutTrustedTypes (dom_parser.cc:36-43)
        // supplies the Window URL to DocumentInit before parsing any markup.
        document.SetCreatedDocumentURL(created, document.DocumentURL().to_owned());
        let target = document.NodeHandle(created);
        // dom_parser.cc:43-46: no declarative shadow roots. Set the MIME
        // type only after the selected parser has populated this document.
        document.setAllowDeclarativeShadowRoots(target, false);
        if let Some(xml) = xml {
            let decoded = mutation
                .utf16_value
                .as_deref()
                .map(String::from_utf16_lossy);
            ParseXMLIntoDocument(
                document,
                target,
                decoded.as_deref().unwrap_or(&mutation.value),
                xml,
            )?;
        } else {
            let encoded;
            let units = match mutation.utf16_value.as_deref() {
                Some(units) => units,
                None => {
                    encoded = mutation.value.encode_utf16().collect::<Vec<_>>();
                    &encoded
                }
            };
            self.html.ParseInto(document, target, units)?;
        }
        document.SetMimeType(created, mime_type.to_owned());
        Ok(target)
    }
}

/// Document::SetContent for an XMLDocument (XMLDocumentParser over the new
/// Document): a fatal error stops the parse and XMLErrors::
/// InsertErrorMessageBlock reports it in the Document
/// (xml_document_parser.cc EndDocument -> InsertErrorMessageBlock).
fn ParseXMLIntoDocument(
    document: &mut PersistentDocument,
    target: dom::Node,
    markup: &str,
    engine: &dyn IXMLParserEngine,
) -> Result<(), DOMMutationError> {
    let mut host = InertHTMLParserHost;
    let mut parser = engine
        .CreateParser(document, target)
        .map_err(|_| DOMException {
            kind: DOMExceptionKind::NotSupportedError,
            message: "could not create XML parser",
        })?;
    if parser.Lifecycle().Document() != Some(target) {
        parser.Detach();
        return Err(DOMException {
            kind: DOMExceptionKind::LogicError,
            message: "XML parser belongs to another document",
        });
    }
    parser.Append(markup);
    parser.FinishInput();
    let mut error = None;
    while !parser.IsFinished() {
        match parser.PumpWithTimeBudget(document, &mut host, usize::MAX, Duration::MAX) {
            Ok(result) => {
                if result.status == HTMLParserStatus::kWaitingForScript {
                    parser.ResumeAfterScript();
                }
            }
            Err(failure) => {
                error = Some(failure.to_string());
                break;
            }
        }
    }
    if !parser.Lifecycle().IsStopped() {
        parser.StopParsing();
    }
    parser.Detach();
    if let Some(error) = error {
        let index = target.Index(document).ok_or(DOMException {
            kind: DOMExceptionKind::LogicError,
            message: "XML document no longer exists",
        })?;
        InsertErrorMessageBlock(document, index, &ErrorMessage(&error));
    }
    Ok(())
}

/// XMLErrors::AppendErrorMessage (xml_errors.cc:82-93): "error on line L at
/// column C: message", from the parser's "XML parse error: L:C message".
fn ErrorMessage(failure: &str) -> String {
    let message = failure.strip_prefix("XML parse error: ").unwrap_or(failure);
    let position = message.split_once(' ').and_then(|(position, text)| {
        let (line, column) = position.split_once(':')?;
        Some((line.parse::<u64>().ok()?, column.parse::<u64>().ok()?, text))
    });
    match position {
        Some((line, column, text)) => {
            format!("error on line {line} at column {column}: {text}\n")
        }
        None => format!("error: {message}\n"),
    }
}

fn StyleAttribute(value: &str) -> Vec<DOMAttribute> {
    vec![DOMAttribute {
        local_name: "style".into(),
        value: value.into(),
        ..Default::default()
    }]
}

/// CreateXHTMLParserErrorHeader (xml_errors.cc:95-133).
fn CreateXHTMLParserErrorHeader(document: &mut PersistentDocument, messages: &str) -> usize {
    let report = document.CreateElementWithQualifiedName(
        DOMNamespace::kHTML,
        foundation::QualifiedName::new(
            foundation::AtomicString::default(),
            foundation::AtomicString::from_str("parsererror"),
            foundation::AtomicString::from_str(XHTML_NAMESPACE),
        ),
        StyleAttribute(
            "display: block; white-space: pre; border: 2px solid #c77; padding: 0 1em 0 1em; \
             margin: 1em; background-color: #fdd; color: black",
        ),
    );
    let h3 = document.CreateElement(DOMNamespace::kHTML, "h3".into(), Vec::new());
    document.AppendChild(report, h3);
    document.AppendText(h3, "This page contains the following errors:");
    let fixed = document.CreateElement(
        DOMNamespace::kHTML,
        "div".into(),
        StyleAttribute("font-family:monospace;font-size:12px"),
    );
    document.AppendChild(report, fixed);
    document.AppendText(fixed, messages);
    let h3 = document.CreateElement(DOMNamespace::kHTML, "h3".into(), Vec::new());
    document.AppendChild(report, h3);
    document.AppendText(
        h3,
        "Below is a rendering of the page up to the first error.",
    );
    report
}

/// XMLErrors::InsertErrorMessageBlock (xml_errors.cc:135-213) on the
/// Document node `target`.
fn InsertErrorMessageBlock(document: &mut PersistentDocument, target: usize, messages: &str) {
    let container = match document.DocumentElementOf(target) {
        None => {
            let root = document.CreateElement(DOMNamespace::kHTML, "html".into(), Vec::new());
            let body = document.CreateElement(DOMNamespace::kHTML, "body".into(), Vec::new());
            document.AppendChild(root, body);
            document.AppendChild(target, root);
            body
        }
        Some(element) if document.Node(element).Namespace() == DOMNamespace::kSVG => {
            let root = document.CreateElement(DOMNamespace::kHTML, "html".into(), Vec::new());
            let head = document.CreateElement(DOMNamespace::kHTML, "head".into(), Vec::new());
            let style = document.CreateElement(DOMNamespace::kHTML, "style".into(), Vec::new());
            document.AppendChild(head, style);
            document.AppendText(
                style,
                "html, body { height: 100% } parsererror + svg { width: 100%; height: 100% }",
            );
            document.AppendChild(root, head);
            let body = document.CreateElement(DOMNamespace::kHTML, "body".into(), Vec::new());
            document.AppendChild(root, body);
            document.Remove(element);
            document.AppendChild(body, element);
            document.AppendChild(target, root);
            body
        }
        Some(element) => element,
    };
    let report = CreateXHTMLParserErrorHeader(document, messages);
    match document.Node(container).Children().first().copied() {
        Some(first) => document.InsertBefore(container, report, first),
        None => document.AppendChild(container, report),
    }
}
