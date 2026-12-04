//! Markup serialization behind Element.innerHTML / outerHTML and
//! XMLSerializer-style fragment output (moved from the free functions of
//! crates/script/webapi/webapi/src/dom_bindings.rs; Blink
//! core/editing/serializers/markup_accumulator.cc).

use dom::persistent_document::{DOMNamespace, DOMNodeType};
use dom::Document;

// cpp: webapi/dom_bindings.cc:77-85
pub fn AppendEscaped(text: &str, output: &mut String, attribute: bool) {
    for character in text.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' if !attribute => output.push_str("&gt;"),
            '"' if attribute => output.push_str("&quot;"),
            _ => output.push(character),
        }
    }
}

// cpp: webapi/dom_bindings.cc:87-92
pub fn IsVoidHTMLElement(name: &str) -> bool {
    [
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param",
        "source", "track", "wbr",
    ]
    .contains(&name)
}

// cpp: webapi/dom_bindings.cc:94-130
pub fn SerializeNode(document: &Document, index: usize, output: &mut String) {
    let node = document.Node(index);
    if node.IsCDATASection() && !document.IsInHTMLDocument(index) {
        output.push_str("<![CDATA[");
        output.push_str(node.Data());
        output.push_str("]]>");
        return;
    }
    if node.Type() == DOMNodeType::kText {
        AppendEscaped(node.Data(), output, false);
        return;
    }
    if node.Type() == DOMNodeType::kComment {
        output.push_str("<!--");
        output.push_str(node.Data());
        output.push_str("-->");
        return;
    }
    if matches!(
        node.Type(),
        DOMNodeType::kDocument | DOMNodeType::kDocumentFragment
    ) {
        for &child in node.Children() {
            SerializeNode(document, child, output);
        }
        return;
    }
    if node.Type() != DOMNodeType::kElement {
        return;
    }
    output.push('<');
    output.push_str(node.Name());
    for attribute in node.Attributes() {
        output.push(' ');
        if !attribute.prefix.is_empty() {
            output.push_str(&attribute.prefix);
            output.push(':');
        }
        output.push_str(&attribute.local_name);
        output.push_str("=\"");
        AppendEscaped(&attribute.value, output, true);
        output.push('"');
    }
    output.push('>');
    if node.Namespace() == DOMNamespace::kHTML && IsVoidHTMLElement(node.Name()) {
        return;
    }
    let contents = document.TemplateContents(index).unwrap_or(index);
    for &child in document.Node(contents).Children() {
        SerializeNode(document, child, output);
    }
    output.push_str("</");
    output.push_str(node.Name());
    output.push('>');
}

// cpp: webapi/dom_bindings.cc:132-138
pub fn InnerHTML(document: &Document, index: usize) -> String {
    let mut output = String::new();
    let contents = document.TemplateContents(index).unwrap_or(index);
    for &child in document.Node(contents).Children() {
        SerializeNode(document, child, &mut output);
    }
    output
}

// DOM Parsing and Serialization: Element.outerHTML serializes the element
// itself, whereas innerHTML serializes only its child fragment.
pub fn OuterHTML(document: &Document, index: usize) -> String {
    let mut output = String::new();
    SerializeNode(document, index, &mut output);
    output
}
