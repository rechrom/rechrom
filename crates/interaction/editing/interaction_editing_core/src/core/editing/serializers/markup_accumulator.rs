// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! markup_accumulator.h:55–167; markup_accumulator.cc:93–630,702–785. Serialization borrows
//! the live Document's node/attribute storage; it never creates another DOM tree.
use super::markup_formatter::{self as fmt, ResolveUrls, SerializationType};
mod markup_namespace;
use markup_namespace::NamespaceState;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkupNodeKind {
    Element,
    Text,
    Comment,
    Document,
    DocumentFragment,
    DocumentType,
    ProcessingInstruction,
}
pub struct MarkupAttribute<'a> {
    pub prefix: &'a [u16],
    pub local_name: &'a [u16],
    pub namespace: &'a [u16],
    pub value: &'a [u16],
}
/// Blink's MarkupAccumulator serializes `Node*` of the live Document: this is
/// that Document, borrowed for one serialization. Nodes are its arena indices;
/// traversal never creates another DOM tree.
#[derive(Clone, Copy)]
pub struct MarkupDocument<'a>(pub &'a dom::Document);
impl<'a> MarkupDocument<'a> {
    pub fn GetDocument(&self) -> &'a dom::Document {
        self.0
    }
    /// MarkupAccumulator::SerializationType: Document::IsHTMLDocument selects
    /// HTML serialization, every other document class serializes as XML.
    pub fn SerializationType(&self) -> SerializationType {
        if self.0.DocumentType(self.0.Root()) == dom::persistent_document::DOMDocumentType::kHTML {
            SerializationType::Html
        } else {
            SerializationType::Xml
        }
    }
    /// The serialization type of a MarkupAccumulator started at `node`
    /// (markup_accumulator.cc: its own Document's IsHTMLDocument). A DOMParser
    /// or createDocument Document shares the arena with the Window's.
    pub fn SerializationTypeFor(&self, node: usize) -> SerializationType {
        let owner = self
            .0
            .FindNodeById(self.0.NodeDocumentHandle(node).Id())
            .unwrap_or(self.0.Root());
        if self.0.DocumentType(owner) == dom::persistent_document::DOMDocumentType::kHTML {
            SerializationType::Html
        } else {
            SerializationType::Xml
        }
    }
    pub fn ElementNamespace(&self, node: usize) -> &'a [u16] {
        self.0.Node(node).QualifiedNameUTF16().namespace_uri
    }
    pub fn IsHTMLElement(&self, node: usize) -> bool {
        let node = self.0.Node(node);
        node.Type() == dom::DOMNodeType::kElement && node.Namespace() == dom::DOMNamespace::kHTML
    }
    pub fn IsCDATASection(&self, node: usize) -> bool {
        self.0.Node(node).IsCDATASection()
    }
    /// The XML declaration of the Document node `document`.
    pub fn XMLDeclaration(&self, document: usize) -> Option<(&'a [u16], &'a [u16], Option<bool>)> {
        self.0
            .XMLDeclarationOf(document)
            .map(|d| (d.version.as_ref(), d.encoding.as_ref(), d.standalone))
    }
    pub fn DocumentTypeIdentifiers(&self, node: usize) -> (&'a [u16], &'a [u16]) {
        let attributes = self.0.Node(node).AttributesUTF16();
        (
            attributes.first().map_or(&[], |a| a.value.as_ref()),
            attributes.get(1).map_or(&[], |a| a.value.as_ref()),
        )
    }
    pub fn Kind(&self, node: usize) -> MarkupNodeKind {
        use dom::DOMNodeType as K;
        match self.0.Node(node).Type() {
            K::kElement => MarkupNodeKind::Element,
            K::kText => MarkupNodeKind::Text,
            K::kComment => MarkupNodeKind::Comment,
            K::kDocument => MarkupNodeKind::Document,
            K::kDocumentFragment => MarkupNodeKind::DocumentFragment,
            K::kDocumentType => MarkupNodeKind::DocumentType,
            K::kProcessingInstruction => MarkupNodeKind::ProcessingInstruction,
        }
    }
    /// Element::TagQName().ToString() for elements, Node::nodeName otherwise.
    pub fn QualifiedName(&self, node: usize) -> Vec<u16> {
        let node = self.0.Node(node);
        if node.Type() != dom::DOMNodeType::kElement {
            return node.NameUTF16().to_vec();
        }
        let name = node.QualifiedNameUTF16();
        let mut result = name.prefix.to_vec();
        if !result.is_empty() {
            result.push(58);
        }
        result.extend_from_slice(name.local_name);
        result
    }
    pub fn Data(&self, node: usize) -> &'a [u16] {
        self.0.CharacterDataUTF16Slice(node)
    }
    pub fn ChildCount(&self, node: usize) -> usize {
        self.0.Node(node).Children().len()
    }
    pub fn ChildAt(&self, node: usize, index: usize) -> usize {
        self.0.Node(node).Children()[index]
    }
    pub fn TemplateContents(&self, node: usize) -> Option<usize> {
        self.0.TemplateContents(node)
    }
    /// ElementCannotHaveEndTag, markup_accumulator.cc (HTML void elements).
    pub fn IsHTMLVoidElement(&self, node: usize) -> bool {
        let node = self.0.Node(node);
        node.Namespace() == dom::DOMNamespace::kHTML
            && matches!(
                node.Name(),
                "area"
                    | "base"
                    | "basefont"
                    | "bgsound"
                    | "br"
                    | "col"
                    | "embed"
                    | "frame"
                    | "hr"
                    | "img"
                    | "input"
                    | "keygen"
                    | "link"
                    | "meta"
                    | "param"
                    | "source"
                    | "track"
                    | "wbr"
            )
    }
    /// MarkupFormatter::EntityMaskForText: raw-text parents (script, style,
    /// xmp, iframe, plaintext, noembed, noframes, scripting-enabled noscript).
    pub fn TextIsRaw(&self, node: usize) -> bool {
        self.0.Node(node).Parent().is_some_and(|parent| {
            let parent = self.0.Node(parent);
            parent.Namespace() == dom::DOMNamespace::kHTML
                && (matches!(
                    parent.Name(),
                    "script" | "style" | "xmp" | "iframe" | "plaintext" | "noembed" | "noframes"
                ) || parent.Name() == "noscript" && self.0.ScriptingEnabled())
        })
    }
    pub fn AttributeCount(&self, node: usize) -> usize {
        self.0.Node(node).AttributesUTF16().len()
    }
    pub fn Attribute(&self, node: usize, index: usize) -> MarkupAttribute<'a> {
        let attribute = &self.0.Node(node).AttributesUTF16()[index];
        let name = attribute.QualifiedNameUTF16();
        MarkupAttribute {
            prefix: name.prefix,
            local_name: name.local_name,
            namespace: name.namespace_uri,
            value: &attribute.value,
        }
    }
    /// MarkupAccumulator::AppendAttribute's ResolveURLs branch: Element::
    /// IsURLAttribute values are completed against the document base URL.
    pub fn ResolvedAttributeValue(
        &self,
        node: usize,
        index: usize,
        resolve: ResolveUrls,
    ) -> Option<Vec<u16>> {
        if resolve == ResolveUrls::None
            || resolve == ResolveUrls::NonLocal
                && self
                    .0
                    .DocumentURL()
                    .get(..5)
                    .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file:"))
            || !self.0.Node(node).IsURLAttribute(index)
        {
            return None;
        }
        let value = &self.0.Node(node).AttributesUTF16()[index].value;
        Some(
            self.0
                .CompleteURLValue(&String::from_utf16_lossy(value))
                .AsStr()
                .encode_utf16()
                .collect(),
        )
    }
    pub fn ElementIsValue(&self, node: usize) -> Option<&'a [u16]> {
        self.0.ElementIsValueUTF16(node)
    }
}
/// MarkupFormatter.cc:188–218,285–343. Non-element formatting is shared by
/// ordinary and range serializers, borrowing the original metadata/code units.
pub(super) fn AppendNonElement(
    document: &MarkupDocument<'_>,
    node: usize,
    serialization: SerializationType,
    out: &mut Vec<u16>,
) {
    match document.Kind(node) {
        MarkupNodeKind::Text => {
            if serialization == SerializationType::Xml && document.IsCDATASection(node) {
                fmt::Append(out, "<![CDATA[");
                out.extend_from_slice(document.Data(node));
                fmt::Append(out, "]]>");
            } else {
                fmt::AppendCharactersReplacingEntities(
                    out,
                    document.Data(node),
                    if serialization == SerializationType::Xml {
                        fmt::PCDATA
                    } else if document.TextIsRaw(node) {
                        0
                    } else {
                        fmt::HTML_PCDATA
                    },
                );
            }
        }
        MarkupNodeKind::Comment => {
            fmt::Append(out, "<!--");
            out.extend_from_slice(document.Data(node));
            fmt::Append(out, "-->");
        }
        MarkupNodeKind::DocumentType => {
            let name = document.QualifiedName(node);
            if name.is_empty() {
                return;
            }
            fmt::Append(out, "<!DOCTYPE ");
            out.extend(name);
            let (public, system) = document.DocumentTypeIdentifiers(node);
            if !public.is_empty() {
                fmt::Append(out, " PUBLIC \"");
                out.extend_from_slice(public);
                out.push(34);
                if !system.is_empty() {
                    fmt::Append(out, " \"");
                    out.extend_from_slice(system);
                    out.push(34);
                }
            } else if !system.is_empty() {
                fmt::Append(out, " SYSTEM \"");
                out.extend_from_slice(system);
                out.push(34);
            }
            out.push(62);
        }
        MarkupNodeKind::ProcessingInstruction => {
            fmt::Append(out, "<?");
            out.extend(document.QualifiedName(node));
            out.push(32);
            out.extend_from_slice(document.Data(node));
            fmt::Append(out, "?>");
        }
        MarkupNodeKind::Document => {
            if let Some((version, encoding, standalone)) = document.XMLDeclaration(node) {
                fmt::Append(out, "<?xml version=\"");
                out.extend_from_slice(version);
                if !encoding.is_empty() {
                    fmt::Append(out, "\" encoding=\"");
                    out.extend_from_slice(encoding);
                }
                if let Some(standalone) = standalone {
                    fmt::Append(out, "\" standalone=\"");
                    fmt::Append(out, if standalone { "yes" } else { "no" });
                }
                fmt::Append(out, "\"?>");
            }
        }
        MarkupNodeKind::DocumentFragment => {}
        MarkupNodeKind::Element => unreachable!("element serializer owns element formatting"),
    }
}
pub(super) fn ShouldSelfClose(
    document: &MarkupDocument<'_>,
    node: usize,
    serialization: SerializationType,
) -> bool {
    serialization == SerializationType::Xml
        && document.ChildCount(node) == 0
        && (!document.IsHTMLElement(node) || document.IsHTMLVoidElement(node))
}
fn AppendAttributes(
    document: &MarkupDocument<'_>,
    node: usize,
    resolve: ResolveUrls,
    out: &mut Vec<u16>,
) {
    let has_is = (0..document.AttributeCount(node)).any(|i| {
        let a = document.Attribute(node, i);
        a.namespace.is_empty() && a.local_name.iter().copied().eq("is".encode_utf16())
    });
    if !has_is {
        if let Some(value) = document.ElementIsValue(node) {
            fmt::AppendAttribute(out, &[], &[105, 115], value);
        }
    }
    for index in 0..document.AttributeCount(node) {
        let a = document.Attribute(node, index);
        let namespace = String::from_utf16_lossy(a.namespace);
        let prefix = match namespace.as_str() {
            "http://www.w3.org/XML/1998/namespace" => Some("xml"),
            "http://www.w3.org/1999/xlink" => Some("xlink"),
            "http://www.w3.org/2000/xmlns/"
                if a.prefix.is_empty()
                    && !a.local_name.iter().copied().eq("xmlns".encode_utf16()) =>
            {
                Some("xmlns")
            }
            _ => None,
        }
        .map(|s| s.encode_utf16().collect::<Vec<_>>());
        let value = document.ResolvedAttributeValue(node, index, resolve);
        fmt::AppendAttribute(
            out,
            prefix.as_deref().unwrap_or(a.prefix),
            a.local_name,
            value.as_deref().unwrap_or(a.value),
        );
    }
}
fn SerializeNodes(
    document: &MarkupDocument<'_>,
    node: usize,
    children_only: bool,
    resolve: ResolveUrls,
    serialization: SerializationType,
    namespaces: &mut NamespaceState,
    out: &mut Vec<u16>,
) {
    let kind = document.Kind(node);
    let mut name = document.QualifiedName(node);
    if kind == MarkupNodeKind::Element && serialization == SerializationType::Xml {
        namespaces.Push();
    }
    if !children_only {
        if kind == MarkupNodeKind::Element {
            if serialization == SerializationType::Xml {
                name = namespaces.AppendElement(document, node, resolve, out);
            } else {
                out.push(60);
                out.extend_from_slice(&name);
                AppendAttributes(document, node, resolve, out);
            }
            if ShouldSelfClose(document, node, serialization) {
                if document.IsHTMLElement(node) {
                    out.push(32);
                }
                out.push(47);
            }
            out.push(62);
        } else {
            AppendNonElement(document, node, serialization, out);
        }
    }
    let has_end_tag = !(kind == MarkupNodeKind::Element
        && serialization == SerializationType::Html
        && document.IsHTMLVoidElement(node));
    if has_end_tag {
        let parent = document.TemplateContents(node).unwrap_or(node);
        for index in 0..document.ChildCount(parent) {
            SerializeNodes(
                document,
                document.ChildAt(parent, index),
                false,
                resolve,
                serialization,
                namespaces,
                out,
            );
        }
        if kind == MarkupNodeKind::Element
            && !children_only
            && !ShouldSelfClose(document, node, serialization)
        {
            fmt::Append(out, "</");
            out.extend(name);
            out.push(62);
        }
    }
    if kind == MarkupNodeKind::Element && serialization == SerializationType::Xml {
        namespaces.Pop();
    }
}
pub fn CreateMarkup(
    document: &MarkupDocument<'_>,
    node: usize,
    children_only: bool,
    resolve: ResolveUrls,
) -> Vec<u16> {
    CreateMarkupWithSerializationType(
        document,
        node,
        children_only,
        resolve,
        document.SerializationTypeFor(node),
    )
}
/// MarkupAccumulator(resolve_urls, serialization_type).SerializeNodes: an
/// explicit serialization type (XMLSerializer forces kXML,
/// xml_serializer.cc).
pub fn CreateMarkupWithSerializationType(
    document: &MarkupDocument<'_>,
    node: usize,
    children_only: bool,
    resolve: ResolveUrls,
    serialization: SerializationType,
) -> Vec<u16> {
    let mut result = Vec::new();
    SerializeNodes(
        document,
        node,
        children_only,
        resolve,
        serialization,
        &mut NamespaceState::new(),
        &mut result,
    );
    result
}

/// XMLSerializer::serializeToString (xml_serializer.cc):
/// MarkupAccumulator(ResolveUrls::kNone, SerializationType::kXML)
/// .SerializeNodes(root, kIncludeNode).
pub fn SerializeToXMLString(document: &dom::Document, node: usize) -> String {
    String::from_utf16_lossy(&CreateMarkupWithSerializationType(
        &MarkupDocument(document),
        node,
        false,
        ResolveUrls::None,
        SerializationType::Xml,
    ))
}

#[cfg(test)]
mod tests;
