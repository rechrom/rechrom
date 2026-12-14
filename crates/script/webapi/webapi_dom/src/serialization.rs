//! Markup serialization behind Element.innerHTML / outerHTML and
//! XMLSerializer-style fragment output (moved from the free functions of
//! crates/script/webapi/webapi/src/dom_bindings.rs; Blink
//! core/editing/serializers/markup_accumulator.cc).

use dom::persistent_document::{DOMNamespace, DOMNodeType};
use dom::Document;

// cpp: core/editing/serializers/markup_formatter.h:42-67 EntityMask.
const ENTITY_AMP: u8 = 0x01;
const ENTITY_LT: u8 = 0x02;
const ENTITY_GT: u8 = 0x04;
const ENTITY_QUOT: u8 = 0x08;
const ENTITY_NBSP: u8 = 0x10;
const ENTITY_TAB: u8 = 0x20;
const ENTITY_LINE_FEED: u8 = 0x40;
const ENTITY_CARRIAGE_RETURN: u8 = 0x80;
const ENTITY_MASK_IN_CDATA: u8 = 0;
const ENTITY_MASK_IN_PCDATA: u8 = ENTITY_AMP | ENTITY_LT | ENTITY_GT;
const ENTITY_MASK_IN_HTML_PCDATA: u8 = ENTITY_MASK_IN_PCDATA | ENTITY_NBSP;
const ENTITY_MASK_IN_ATTRIBUTE_VALUE: u8 = ENTITY_AMP
    | ENTITY_QUOT
    | ENTITY_LT
    | ENTITY_GT
    | ENTITY_TAB
    | ENTITY_LINE_FEED
    | ENTITY_CARRIAGE_RETURN;
const ENTITY_MASK_IN_HTML_ATTRIBUTE_VALUE: u8 =
    ENTITY_AMP | ENTITY_QUOT | ENTITY_LT | ENTITY_GT | ENTITY_NBSP;

// cpp: core/editing/serializers/markup_formatter.cc:59-160
// MarkupFormatter::AppendCharactersReplacingEntities over kEntityMaps.
fn AppendCharactersReplacingEntities(text: &str, mask: u8, output: &mut String) {
    if mask == 0 {
        output.push_str(text);
        return;
    }
    for character in text.chars() {
        let (entity, reference) = match character {
            '&' => (ENTITY_AMP, "&amp;"),
            '<' => (ENTITY_LT, "&lt;"),
            '>' => (ENTITY_GT, "&gt;"),
            '"' => (ENTITY_QUOT, "&quot;"),
            '\u{a0}' => (ENTITY_NBSP, "&nbsp;"),
            '\t' => (ENTITY_TAB, "&#9;"),
            '\n' => (ENTITY_LINE_FEED, "&#10;"),
            '\r' => (ENTITY_CARRIAGE_RETURN, "&#13;"),
            _ => (0, ""),
        };
        if entity & mask != 0 {
            output.push_str(reference);
        } else {
            output.push(character);
        }
    }
}

/// Text (`attribute` false) or an attribute value (true) of an HTML
/// serialization: kEntityMaskInHtmlPcdata / kEntityMaskInHtmlAttributeValue
/// (markup_formatter.cc:244-251, 397-430).
pub fn AppendEscaped(text: &str, output: &mut String, attribute: bool) {
    let mask = if attribute {
        ENTITY_MASK_IN_HTML_ATTRIBUTE_VALUE
    } else {
        ENTITY_MASK_IN_HTML_PCDATA
    };
    AppendCharactersReplacingEntities(text, mask, output);
}

// cpp: core/editing/serializers/markup_formatter.cc:397-430
// MarkupFormatter::EntityMaskForText. The raw-text parents serialize their
// text unescaped (kEntityMaskInCdata), so script.innerHTML round-trips; a
// NOSCRIPT child does so only when its document has a DOMWindow with
// scripting enabled (the Window's Document is the arena root; a
// DOMImplementation document has no Window).
fn EntityMaskForText(document: &Document, index: usize) -> u8 {
    if !document.IsInHTMLDocument(index) {
        return ENTITY_MASK_IN_PCDATA;
    }
    let Some(parent) = document.Node(index).Parent() else {
        return ENTITY_MASK_IN_HTML_PCDATA;
    };
    let parent_node = document.Node(parent);
    if parent_node.Type() != DOMNodeType::kElement
        || parent_node.Namespace() != DOMNamespace::kHTML
    {
        return ENTITY_MASK_IN_HTML_PCDATA;
    }
    let is_noscript_tag_with_script_enabled = parent_node.Name() == "noscript"
        && document.NodeDocumentHandle(index) == document.RootHandle();
    if matches!(
        parent_node.Name(),
        "script" | "style" | "xmp" | "iframe" | "plaintext" | "noembed" | "noframes"
    ) || is_noscript_tag_with_script_enabled
    {
        return ENTITY_MASK_IN_CDATA;
    }
    ENTITY_MASK_IN_HTML_PCDATA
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
        // MarkupFormatter::AppendText (markup_formatter.cc:270-273).
        AppendCharactersReplacingEntities(node.Data(), EntityMaskForText(document, index), output);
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
        // MarkupFormatter::AppendAttributeValue (markup_formatter.cc:244-251).
        let mask = if document.IsInHTMLDocument(index) {
            ENTITY_MASK_IN_HTML_ATTRIBUTE_VALUE
        } else {
            ENTITY_MASK_IN_ATTRIBUTE_VALUE
        };
        AppendCharactersReplacingEntities(&attribute.value, mask, output);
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
