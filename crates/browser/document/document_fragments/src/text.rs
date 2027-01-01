// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! serialization.cc:544–685 and editing_utilities.cc:1319–1338, pinned
//! 6c1d401fcca5. Fragment nodes belong to the destination Document throughout.
use interaction::embedder::editing::{
    DefaultParagraphElementTag, StringWithRebalancedWhitespace, TextFragmentContext,
};

const APPLE_INTERCHANGE_NEWLINE: &str = "Apple-interchange-newline";

/// The destination Document's node factory (Document::CreateDocumentFragment,
/// createTextNode, CreateRawElement, Element::CloneWithoutChildren) and the
/// detached-fragment tree edits serialization.cc makes on it. Nodes are the
/// Document's arena indices.
struct FragmentDocument<'a>(&'a mut dom::Document);
impl FragmentDocument<'_> {
    fn CreateDocumentFragment(&mut self) -> usize {
        self.0.CreateDocumentFragment()
    }
    fn CreateText(&mut self, text: &[u16]) -> usize {
        self.0.CreateTextUTF16(text)
    }
    fn CreateElement(&mut self, name: &str) -> usize {
        self.0
            .CreateElement(dom::DOMNamespace::kHTML, name.into(), Vec::new())
    }
    fn CloneElementWithoutChildren(&mut self, node: &usize) -> usize {
        self.0.CloneNode(*node, false)
    }
    fn SetAttribute(&mut self, node: &usize, name: &str, value: &str) {
        self.0.SetAttribute(
            *node,
            dom::persistent_document::DOMAttribute {
                local_name: name.into(),
                value: value.into(),
                ..Default::default()
            },
        );
    }
    fn AppendChild(&mut self, parent: &usize, child: &usize) {
        self.0.AppendChild(*parent, *child);
    }
}
fn InterchangeNewline(document: &mut FragmentDocument<'_>) -> usize {
    let br = document.CreateElement("br");
    document.SetAttribute(&br, "class", APPLE_INTERCHANGE_NEWLINE);
    br
}
fn AppendText(document: &mut FragmentDocument<'_>, parent: &usize, text: &[u16]) {
    let text = document.CreateText(text);
    document.AppendChild(parent, &text);
}
fn AppendTabs(document: &mut FragmentDocument<'_>, parent: &usize, count: usize) {
    let span = document.CreateElement("span");
    document.SetAttribute(&span, "style", "white-space:pre");
    AppendText(document, &span, &vec![9; count]);
    document.AppendChild(parent, &span);
}
fn FillContainerFromString(document: &mut FragmentDocument<'_>, paragraph: &usize, text: &[u16]) {
    if text.is_empty() {
        let br = document.CreateElement("br");
        document.AppendChild(paragraph, &br);
        return;
    }
    debug_assert!(!text.contains(&10));
    let mut tabs = 0;
    let count = text.split(|c| *c == 9).count();
    for (index, part) in text.split(|c| *c == 9).enumerate() {
        if !part.is_empty() {
            if tabs != 0 {
                AppendTabs(document, paragraph, tabs);
                tabs = 0;
            }
            AppendText(
                document,
                paragraph,
                &StringWithRebalancedWhitespace(part, index == 0, index + 1 == count),
            );
        }
        if index + 1 != count {
            tabs += 1;
        } else if tabs != 0 {
            AppendTabs(document, paragraph, tabs);
        }
    }
}
/// Source NormalizeLineEndingsToLf: CRLF becomes LF and isolated CR becomes LF;
/// WTF-16 code units, including lone surrogates, otherwise remain unchanged.
fn NormalizeLineEndingsToLf(text: &[u16]) -> Vec<u16> {
    let mut result = Vec::with_capacity(text.len());
    let mut index = 0;
    while let Some(&unit) = text.get(index) {
        if unit == 13 {
            result.push(10);
            index += usize::from(text.get(index + 1) == Some(&10));
        } else {
            result.push(unit);
        }
        index += 1;
    }
    result
}
/// serialization.cc CreateFragmentFromText: builds a detached
/// DocumentFragment in `document`, the destination Document, and returns it.
pub(super) fn CreateFragmentFromText(
    document: &mut dom::Document,
    context: &TextFragmentContext<usize>,
    text: &[u16],
) -> usize {
    let document = &mut FragmentDocument(document);
    let fragment = document.CreateDocumentFragment();
    if text.is_empty() {
        return fragment;
    }
    let text = NormalizeLineEndingsToLf(text);
    if !context.richly_editable || context.preserve_newlines {
        AppendText(document, &fragment, &text);
        if text.last() == Some(&10) {
            let br = InterchangeNewline(document);
            document.AppendChild(&fragment, &br);
        }
        return fragment;
    }
    if !text.contains(&10) {
        FillContainerFromString(document, &fragment, &text);
        return fragment;
    }
    let count = text.split(|c| *c == 10).count();
    for (index, line) in text.split(|c| *c == 10).enumerate() {
        let element = if line.is_empty() && index + 1 == count {
            InterchangeNewline(document)
        } else {
            let element = if let Some(block) = &context.enclosing_block_to_clone {
                document.CloneElementWithoutChildren(block)
            } else {
                document.CreateElement(DefaultParagraphElementTag(
                    context.default_paragraph_separator,
                ))
            };
            FillContainerFromString(document, &element, line);
            element
        };
        document.AppendChild(&fragment, &element);
    }
    fragment
}
