//! Blink core/xml/xpath_util.cc (IsRootDomNode, StringValue,
//! IsValidContextNode, IsXMLSpace) and the XPath view of the Document arena
//! the other modules read: node types, parents, siblings and Attr nodes.

use crate::persistent_document::{
    DOMAttribute, DOMDocumentType, DOMNamespace, DOMNodeType, PersistentDocument,
};

/// xmlns_names::kNamespaceURI.
pub const XMLNS_NAMESPACE_URI: &str = "http://www.w3.org/2000/xmlns/";
/// xml_names::kNamespaceURI.
pub const XML_NAMESPACE_URI: &str = "http://www.w3.org/XML/1998/namespace";

// Node::NodeType (node.h).
pub const kElementNode: u16 = 1;
pub const kAttributeNode: u16 = 2;
pub const kTextNode: u16 = 3;
pub const kCdataSectionNode: u16 = 4;
pub const kProcessingInstructionNode: u16 = 7;
pub const kCommentNode: u16 = 8;
pub const kDocumentNode: u16 = 9;
pub const kDocumentTypeNode: u16 = 10;
pub const kDocumentFragmentNode: u16 = 11;

/// One XPath node: a node of the arena, an Attr of an element (its index in
/// the element's attribute list) or the detached Attr given as the context
/// node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum XPathNode {
    Node(usize),
    Attribute { element: usize, index: usize },
    StandaloneAttribute,
}

/// The DOMException codes (and the TypeError) the XPath API throws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XPathExceptionCode {
    kSyntaxError,
    kNamespaceError,
    kNotSupportedError,
    kInvalidStateError,
    /// ExceptionState::ThrowTypeError.
    kTypeError,
}

impl XPathExceptionCode {
    /// The DOMException name (unused for kTypeError).
    pub fn Name(self) -> &'static str {
        match self {
            Self::kSyntaxError => "SyntaxError",
            Self::kNamespaceError => "NamespaceError",
            Self::kNotSupportedError => "NotSupportedError",
            Self::kInvalidStateError => "InvalidStateError",
            Self::kTypeError => "TypeError",
        }
    }
}

/// An exception the XPath API throws (ExceptionState).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XPathException {
    pub code: XPathExceptionCode,
    pub message: String,
}

impl XPathException {
    pub fn new(code: XPathExceptionCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// The Document arena as XPath reads it, with the detached context Attr (if
/// any) and the Document it was created by (its tree scope).
#[derive(Clone, Copy)]
pub struct XPathTree<'a> {
    pub document: &'a PersistentDocument,
    pub standalone: Option<&'a DOMAttribute>,
    pub standalone_document: usize,
}

impl<'a> XPathTree<'a> {
    pub fn new(document: &'a PersistentDocument) -> Self {
        Self {
            document,
            standalone: None,
            standalone_document: document.Root(),
        }
    }

    /// Node::getNodeType.
    pub fn NodeType(&self, node: XPathNode) -> u16 {
        match node {
            XPathNode::Node(index) => {
                let node = self.document.Node(index);
                match node.Type() {
                    DOMNodeType::kElement => kElementNode,
                    DOMNodeType::kText if node.IsCDATASection() => kCdataSectionNode,
                    DOMNodeType::kText => kTextNode,
                    DOMNodeType::kProcessingInstruction => kProcessingInstructionNode,
                    DOMNodeType::kComment => kCommentNode,
                    DOMNodeType::kDocument => kDocumentNode,
                    DOMNodeType::kDocumentType => kDocumentTypeNode,
                    DOMNodeType::kDocumentFragment => kDocumentFragmentNode,
                }
            }
            XPathNode::Attribute { .. } | XPathNode::StandaloneAttribute => kAttributeNode,
        }
    }

    pub fn IsAttributeNode(&self, node: XPathNode) -> bool {
        !matches!(node, XPathNode::Node(_))
    }

    /// The element `node` is, if it is one.
    pub fn AsElement(&self, node: XPathNode) -> Option<usize> {
        match node {
            XPathNode::Node(index) if self.document.Node(index).Type() == DOMNodeType::kElement => {
                Some(index)
            }
            _ => None,
        }
    }

    /// Node::parentNode (an Attr has none).
    pub fn ParentNode(&self, node: XPathNode) -> Option<usize> {
        match node {
            XPathNode::Node(index) => self.document.Node(index).Parent(),
            _ => None,
        }
    }

    /// Attr::ownerElement.
    pub fn OwnerElement(&self, node: XPathNode) -> Option<usize> {
        match node {
            XPathNode::Attribute { element, .. } => Some(element),
            _ => None,
        }
    }

    pub fn FirstChild(&self, node: usize) -> Option<usize> {
        self.document.Node(node).Children().first().copied()
    }

    pub fn LastChild(&self, node: usize) -> Option<usize> {
        self.document.Node(node).Children().last().copied()
    }

    pub fn NextSibling(&self, node: usize) -> Option<usize> {
        self.document.Node(node).NextSibling()
    }

    pub fn PreviousSibling(&self, node: usize) -> Option<usize> {
        self.document.Node(node).PreviousSibling()
    }

    /// Element::Attributes (the synchronized attribute list).
    pub fn Attributes(&self, element: usize) -> &'a [DOMAttribute] {
        self.document.Node(element).Attributes()
    }

    /// The Attr `node` is, if it is one.
    pub fn Attribute(&self, node: XPathNode) -> Option<&'a DOMAttribute> {
        match node {
            XPathNode::Attribute { element, index } => self.Attributes(element).get(index),
            XPathNode::StandaloneAttribute => self.standalone,
            XPathNode::Node(_) => None,
        }
    }

    /// Node::nodeValue of an Attr, ProcessingInstruction, Comment, Text or
    /// CDATASection.
    pub fn NodeValue(&self, node: XPathNode) -> String {
        match node {
            XPathNode::Node(index) => self.document.Node(index).Data().to_owned(),
            _ => self.Attribute(node).map_or_else(String::new, |attribute| attribute.value.clone()),
        }
    }

    /// Node::nodeName of the nodes IsValidContextNode rejects and of a
    /// processing instruction (its target).
    pub fn NodeName(&self, node: XPathNode) -> String {
        match node {
            XPathNode::Node(index) => {
                let data = self.document.Node(index);
                match data.Type() {
                    DOMNodeType::kDocument => "#document".into(),
                    DOMNodeType::kDocumentFragment => "#document-fragment".into(),
                    DOMNodeType::kText if data.IsCDATASection() => "#cdata-section".into(),
                    DOMNodeType::kText => "#text".into(),
                    DOMNodeType::kComment => "#comment".into(),
                    DOMNodeType::kElement if data.Namespace() == DOMNamespace::kHTML => {
                        self.ElementQualifiedName(index).to_ascii_uppercase()
                    }
                    DOMNodeType::kElement => self.ElementQualifiedName(index),
                    _ => data.Name().to_owned(),
                }
            }
            _ => self.Attribute(node).map_or_else(String::new, |attribute| {
                if attribute.prefix.is_empty() {
                    attribute.local_name.clone()
                } else {
                    format!("{}:{}", attribute.prefix, attribute.local_name)
                }
            }),
        }
    }

    fn ElementQualifiedName(&self, element: usize) -> String {
        let prefix = self.ElementPrefix(element);
        let local_name = self.ElementLocalName(element);
        if prefix.is_empty() {
            local_name.to_owned()
        } else {
            format!("{prefix}:{local_name}")
        }
    }

    /// Element::localName.
    pub fn ElementLocalName(&self, element: usize) -> &'a str {
        self.document.Node(element).Name()
    }

    /// Element::namespaceURI (`None` for the null namespace).
    pub fn ElementNamespaceURI(&self, element: usize) -> Option<String> {
        let namespace = self.document.Node(element).TagQName().NamespaceURI();
        if namespace.IsNull() {
            return None;
        }
        let namespace = namespace.Utf8();
        (!namespace.is_empty()).then_some(namespace)
    }

    /// Element::prefix ("" for none).
    pub fn ElementPrefix(&self, element: usize) -> String {
        let prefix = self.document.Node(element).TagQName().Prefix();
        if prefix.IsNull() {
            String::new()
        } else {
            prefix.Utf8()
        }
    }

    /// Element::IsHTMLElement.
    pub fn IsHTMLElement(&self, element: usize) -> bool {
        self.document.Node(element).Namespace() == DOMNamespace::kHTML
    }

    /// The Document node of `node` (Node::GetDocument).
    pub fn DocumentOf(&self, node: XPathNode) -> usize {
        match node {
            XPathNode::Node(index) => {
                let handle = self.document.NodeDocumentHandle(index);
                self.document.FindNodeById(handle.Id()).unwrap_or(self.document.Root())
            }
            XPathNode::Attribute { element, .. } => self.DocumentOf(XPathNode::Node(element)),
            XPathNode::StandaloneAttribute => self.standalone_document,
        }
    }

    /// Document::IsHTMLDocument (IsA<HTMLDocument>).
    pub fn IsHTMLDocument(&self, node: XPathNode) -> bool {
        self.document.DocumentType(self.DocumentOf(node)) == DOMDocumentType::kHTML
    }

    /// NodeTraversal::Next(node, stay_within).
    pub fn NextWithin(&self, node: usize, stay_within: Option<usize>) -> Option<usize> {
        self.document.NextNodeWithin(node, stay_within, false)
    }

    /// NodeTraversal::Previous(node): the previous sibling's last
    /// descendant, else the parent.
    pub fn Previous(&self, node: usize) -> Option<usize> {
        if let Some(mut previous) = self.PreviousSibling(node) {
            while let Some(last) = self.LastChild(previous) {
                previous = last;
            }
            return Some(previous);
        }
        self.document.Node(node).Parent()
    }

    /// NodeTraversal::DescendantsOf(root): the descendants in tree order.
    pub fn Descendants(&self, root: usize) -> Descendants<'a> {
        Descendants {
            tree: *self,
            root,
            next: self.NextWithin(root, Some(root)),
        }
    }

    /// NodeTraversal::HighestAncestorOrSelf.
    pub fn HighestAncestorOrSelf(&self, mut node: usize) -> usize {
        while let Some(parent) = self.document.Node(node).Parent() {
            node = parent;
        }
        node
    }

    /// Node::isConnected.
    pub fn IsConnected(&self, node: XPathNode) -> bool {
        match node {
            XPathNode::Node(index) => self.document.IsConnectedToDocument(index),
            _ => false,
        }
    }

    /// Node::IsInShadowTree.
    pub fn IsInShadowTree(&self, node: XPathNode) -> bool {
        match node {
            XPathNode::Node(index) => self.document.IsInShadowTree(index),
            _ => false,
        }
    }
}

/// NodeTraversal::DescendantsOf.
pub struct Descendants<'a> {
    tree: XPathTree<'a>,
    root: usize,
    next: Option<usize>,
}

impl Iterator for Descendants<'_> {
    type Item = usize;
    fn next(&mut self) -> Option<usize> {
        let current = self.next?;
        self.next = self.tree.NextWithin(current, Some(self.root));
        Some(current)
    }
}

// cpp: xpath_util.cc IsRootDomNode.
pub fn IsRootDomNode(tree: &XPathTree<'_>, node: XPathNode) -> bool {
    tree.ParentNode(node).is_none()
}

// cpp: xpath_util.cc StringValue: the 'string-value' of `node`
// (https://www.w3.org/TR/xpath/#data-model).
pub fn StringValue(tree: &XPathTree<'_>, node: XPathNode) -> String {
    match tree.NodeType(node) {
        kAttributeNode | kProcessingInstructionNode | kCommentNode | kTextNode
        | kCdataSectionNode => tree.NodeValue(node),
        _ => {
            let XPathNode::Node(index) = node else {
                return String::new();
            };
            if IsRootDomNode(tree, node) || tree.AsElement(node).is_some() {
                let mut result = String::new();
                for descendant in tree.Descendants(index) {
                    if tree.document.Node(descendant).Type() == DOMNodeType::kText {
                        result.push_str(tree.document.Node(descendant).Data());
                    }
                }
                return result;
            }
            String::new()
        }
    }
}

// cpp: xpath_util.cc IsValidContextNode.
pub fn IsValidContextNode(tree: &XPathTree<'_>, node: XPathNode) -> bool {
    !matches!(tree.NodeType(node), kDocumentFragmentNode | kDocumentTypeNode)
}

// cpp: xpath_util.cc IsXMLSpace (https://www.w3.org/TR/REC-xml/#NT-S).
pub fn IsXMLSpace(ch: u16) -> bool {
    ch <= 0x20 && (ch == 0x20 || ch == 0x09 || ch == 0x0D || ch == 0x0A)
}

/// String::SimplifyWhiteSpace(is_white_space) (string_impl.cc): runs of
/// white space become one space, leading and trailing white space go.
pub fn SimplifyWhiteSpace(text: &str, is_white_space: fn(u16) -> bool) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut out: Vec<u16> = Vec::with_capacity(units.len());
    let mut pending_space = false;
    for &unit in &units {
        if is_white_space(unit) {
            pending_space = !out.is_empty();
            continue;
        }
        if pending_space {
            out.push(b' ' as u16);
            pending_space = false;
        }
        out.push(unit);
    }
    String::from_utf16_lossy(&out)
}

/// String::StripWhiteSpace() (IsSpaceOrNewline).
pub fn StripWhiteSpace(text: &str) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let is_space = foundation::unicode::IsSpaceOrNewline;
    let start = units.iter().position(|&unit| !is_space(unit)).unwrap_or(units.len());
    let end = units.iter().rposition(|&unit| !is_space(unit)).map_or(start, |end| end + 1);
    String::from_utf16_lossy(&units[start..end.max(start)])
}
