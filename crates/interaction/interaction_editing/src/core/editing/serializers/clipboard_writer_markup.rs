// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! The markup the async Clipboard API's string writers put on the system
//! clipboard (Chromium modules/clipboard/clipboard_writer.cc, ClipboardHtmlWriter
//! and ClipboardSvgWriter ::WriteString, at 6c1d401f):
//! DOMParser::ParseFromStringWithoutTrustedTypes builds an inert Document of the
//! string (text/html, or image/svg+xml) whose URL is the context Document's,
//! then CreateMarkup(doc, kIncludeNode, ResolveUrls::kAll) serializes it with
//! every URL attribute resolved. The DOMParser Document runs no script.
use crate::core::editing::serializers::{markup_accumulator, markup_formatter::ResolveUrls};

/// `svg`: image/svg+xml (an SVG XMLDocument), else text/html (an
/// HTMLDocument). None when the XML parser produced no Document.
pub fn CreateClipboardWriterMarkup(markup: &str, url: &str, svg: bool) -> Option<String> {
    let mut document = if svg {
        foundation::WEB_MODULES.xml?;
        html_parser::xml_document_parser::ParseSVGDocumentBytes(markup.as_bytes()).ok()?
    } else {
        html_parser::html_parser::ParseHTML(markup)
    };
    document.GetDocumentMut().SetDocumentURL(url.into());
    let native = document.GetDocument();
    let units = markup_accumulator::CreateMarkup(
        &markup_accumulator::MarkupDocument(native),
        native.Root(),
        false,
        ResolveUrls::All,
    );
    Some(String::from_utf16_lossy(&units))
}