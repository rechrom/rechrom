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
use html::document::{InertHTMLParserHost, ParseHTMLIntoDocument};
use parser_contracts::{HTMLParserStatus, IDOMParserEngine, XMLParserFactory};
use std::time::Duration;
use xml_parser::XML_PARSER;

const XHTML_NAMESPACE: &str = "http://www.w3.org/1999/xhtml";

#[derive(Default)]
pub struct DOMParserEngine;

impl IDOMParserEngine for DOMParserEngine {
    fn ParseFromString(
        &self,
        document: &mut PersistentDocument,
        mutation: &DOMMutation,
    ) -> Result<dom::Node, DOMMutationError> {
        let index = ParseFromString(document, mutation)?;
        Ok(document.NodeHandle(index))
    }
}

/// The `kParseFromString` mutation (`dom::dom_mutation`): DOMParser::
/// ParseFromStringWithoutTrustedTypes for SupportedType `mutation.name` and
/// markup `mutation.value`. DocumentInit::WithTypeFrom selects an
/// HTMLDocument for text/html, an SVG XMLDocument for image/svg+xml and an
/// XMLDocument otherwise (document_init.cc ComputeDocumentType); then
/// Document::SetContentFromDOMParser parses the markup and Document::
/// SetMimeType records the type. Returns the new Document node.
pub fn ParseFromString(
    document: &mut PersistentDocument,
    mutation: &DOMMutation,
) -> Result<usize, DOMMutationError> {
    let mime_type = mutation.name.as_str();
    if !dom::dom_mutation::DOM_PARSER_SUPPORTED_TYPES.contains(&mime_type) {
        return Err(DOMException {
            kind: DOMExceptionKind::InvalidArgument,
            message: "invalid DOMParser SupportedType",
        });
    }
    let kind = match mime_type {
        "text/html" => DOMDocumentType::kHTML,
        "image/svg+xml" => DOMDocumentType::kSVG,
        _ => DOMDocumentType::kXML,
    };
    // Reject unavailable types before allocating a node in the caller's arena.
    let xml = if kind == DOMDocumentType::kHTML {
        None
    } else {
        Some(XML_PARSER.ok_or(DOMException {
            kind: DOMExceptionKind::NotSupportedError,
            message: "XML parsing unavailable",
        })?)
    };
    let created = document.CreateXMLDocument(kind);
    debug_assert_eq!(document.Node(created).Id(), mutation.child_node_id);
    // cpp: dom_parser.cc:43: DOMParser never parses declarative shadow
    // roots (Document.parseHTMLUnsafe sets true, document.cc:10234).
    let created_handle = document.NodeHandle(created);
    document.setAllowDeclarativeShadowRoots(created_handle, false);
    if let Some(create) = xml {
        let decoded = mutation
            .utf16_value
            .as_ref()
            .map(|units| String::from_utf16_lossy(units));
        ParseXMLIntoDocument(
            document,
            created,
            decoded.as_deref().unwrap_or(&mutation.value),
            create,
        );
    } else {
        // Document::SetContentFromDOMParser (document.cc:1978-2024): the
        // fast path is an optimization of SetContent, whose result it must
        // equal (document.cc:2005-2010); the full parser is used here.
        let units = match &mutation.utf16_value {
            Some(units) => units.to_vec(),
            None => mutation.value.encode_utf16().collect(),
        };
        ParseHTMLIntoDocument(document, created, &units);
    }
    document.SetMimeType(created, mime_type.to_owned());
    Ok(created)
}

/// SVGResourceDocumentContent::UpdateDocument's static resource Document
/// (svg_resource_document_content.cc:123-146: IsolatedSVGDocumentHost
/// builds an SVG XMLDocument whose content is the response data). The
/// Document is a node of `document`'s arena with no browsing context, as a
/// DOMParser Document is; its scripts never run. Returns the Document node.
pub fn ParseSVGResourceDocument(document: &mut PersistentDocument, markup: &str) -> Option<usize> {
    let create = XML_PARSER?;
    let created = document.CreateXMLDocument(DOMDocumentType::kSVG);
    let created_handle = document.NodeHandle(created);
    document.setAllowDeclarativeShadowRoots(created_handle, false);
    ParseXMLIntoDocument(document, created, markup, create);
    document.SetMimeType(created, "image/svg+xml".to_owned());
    Some(created)
}

/// Document::SetContent for an XMLDocument (XMLDocumentParser over the new
/// Document): a fatal error stops the parse and XMLErrors::
/// InsertErrorMessageBlock reports it in the Document
/// (xml_document_parser.cc EndDocument -> InsertErrorMessageBlock).
fn ParseXMLIntoDocument(
    document: &mut PersistentDocument,
    target: usize,
    markup: &str,
    create: XMLParserFactory,
) {
    let mut host = InertHTMLParserHost;
    let mut parser = create(document, Some(target));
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
                parser.StopParsing();
                break;
            }
        }
    }
    if let Some(error) = error {
        InsertErrorMessageBlock(document, target, &ErrorMessage(&error));
    }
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
