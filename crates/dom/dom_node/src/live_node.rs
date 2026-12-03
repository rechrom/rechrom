// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/layout/layout_object.h
// (LayoutObject::GetNode, `Member<Node> node_`), core/dom/node.h
// (getNodeType, IsElementNode, IsTextNode, IsDocumentNode, parentNode,
// previousSibling, nextSibling, firstChild, lastChild, GetLayoutObject,
// OwnerShadowHost, IsInShadowTree, IsInUserAgentShadowRoot, GetComputedStyle),
// core/dom/element.h (TagQName, HasTagName, FastGetAttribute,
// FastHasAttribute, GetElementRareData), core/dom/character_data.h (data),
// core/html/forms/html_form_control_element.h (IsFormControlElement).
//
//! `LiveNode`: Blink's `const Node&` as Layout reads it.
//!
//! Blink's LayoutObject holds `Member<Node> node_` and reads the node
//! directly (`GetNode()->...`). Rechrom's nodes live in the Document arena,
//! so a borrowed node is the pair (`&PersistentDocument`, arena index): every
//! read below is an O(1) arena or side-table lookup on the live owner. No
//! fact is copied. Layout obtains a `LiveNode` from its `dom_node::Node`
//! handle under the Document lease its lifecycle doors take.

use crate::element_rare_data::ElementRareData;
use crate::persistent_document::{
    DOMInputType, DOMNamespace, DOMNode, DOMNodeType, DOMShadowRootMode, PersistentDocument,
};
use layout_style::style::computed_style::ComputedStyle;

/// A borrowed live node: Blink's `Node&` read through its Document arena.
#[derive(Clone, Copy)]
pub struct LiveNode<'a> {
    document: &'a PersistentDocument,
    index: usize,
}

impl std::fmt::Debug for LiveNode<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LiveNode")
            .field("index", &self.index)
            .field("node", self.Data())
            .finish()
    }
}

impl PartialEq for LiveNode<'_> {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.document, other.document) && self.index == other.index
    }
}
impl Eq for LiveNode<'_> {}

impl PersistentDocument {
    /// The live node `node` names in this Document, or None when it belongs
    /// to another arena or is gone.
    pub fn GetLiveNode(&self, node: crate::Node) -> Option<LiveNode<'_>> {
        node.Index(self).map(|index| LiveNode {
            document: self,
            index,
        })
    }
    /// The live node at arena `index`.
    pub fn LiveNodeAt(&self, index: usize) -> LiveNode<'_> {
        debug_assert!(index < self.NodeCount());
        LiveNode {
            document: self,
            index,
        }
    }
}

impl crate::Node {
    /// Dereference the handle against its live Document (Blink's `*node`).
    pub fn Get(self, document: &PersistentDocument) -> Option<LiveNode<'_>> {
        document.GetLiveNode(self)
    }
}

impl<'a> LiveNode<'a> {
    // Identity.

    /// The owning Document arena (Node::GetDocument).
    pub fn GetDocument(self) -> &'a PersistentDocument {
        self.document
    }
    /// The node's arena index in its Document.
    pub fn Index(self) -> usize {
        self.index
    }
    /// The node's handle (Blink's `Node*`).
    pub fn Handle(self) -> crate::Node {
        self.document.NodeHandle(self.index)
    }
    /// DOMNode::Id: the node id, stable for the node's lifetime.
    pub fn Id(self) -> u64 {
        self.Data().Id()
    }
    /// The arena record itself, for DOM reads not yet named here.
    pub fn Data(self) -> &'a DOMNode {
        self.document.Node(self.index)
    }
    fn At(self, index: Option<usize>) -> Option<LiveNode<'a>> {
        index.map(|index| LiveNode {
            document: self.document,
            index,
        })
    }

    // Node type (node.h).

    pub fn getNodeType(self) -> DOMNodeType {
        self.Data().Type()
    }
    pub fn IsElementNode(self) -> bool {
        self.getNodeType() == DOMNodeType::kElement
    }
    pub fn IsTextNode(self) -> bool {
        self.getNodeType() == DOMNodeType::kText
    }
    pub fn IsDocumentNode(self) -> bool {
        self.getNodeType() == DOMNodeType::kDocument
    }
    pub fn IsDocumentFragment(self) -> bool {
        self.getNodeType() == DOMNodeType::kDocumentFragment
    }
    // Node::IsContainerNode: Document, DocumentFragment (and ShadowRoot) and
    // Element.
    pub fn IsContainerNode(self) -> bool {
        matches!(
            self.getNodeType(),
            DOMNodeType::kElement | DOMNodeType::kDocument | DOMNodeType::kDocumentFragment
        )
    }
    /// The Element handle when this is an element (DynamicTo<Element>).
    pub fn AsElement(self) -> Option<crate::Element> {
        self.document.ElementHandle(self.index)
    }

    // Tree (node.h).

    pub fn parentNode(self) -> Option<LiveNode<'a>> {
        self.At(self.Data().Parent())
    }
    pub fn previousSibling(self) -> Option<LiveNode<'a>> {
        self.At(self.Data().PreviousSibling())
    }
    pub fn nextSibling(self) -> Option<LiveNode<'a>> {
        self.At(self.Data().NextSibling())
    }
    pub fn firstChild(self) -> Option<LiveNode<'a>> {
        self.At(self.Data().Children().first().copied())
    }
    pub fn lastChild(self) -> Option<LiveNode<'a>> {
        self.At(self.Data().Children().last().copied())
    }
    // Node::ParentOrShadowHostElement.
    pub fn ParentOrShadowHostElement(self) -> Option<LiveNode<'a>> {
        self.At(self.document.ParentOrShadowHostElement(self.index))
    }
    // LayoutTreeBuilderTraversal::Parent (flat tree, layout-tree parent).
    pub fn LayoutTreeBuilderParent(self) -> Option<LiveNode<'a>> {
        self.At(self.document.LayoutTreeBuilderParent(self.index))
    }
    // Node::OwnerShadowHost.
    pub fn OwnerShadowHost(self) -> Option<LiveNode<'a>> {
        self.At(self.document.OwnerShadowHost(self.index))
    }
    pub fn IsInShadowTree(self) -> bool {
        self.document.IsInShadowTree(self.index)
    }
    // Node::IsInUserAgentShadowRoot: the containing ShadowRoot is a UA root.
    pub fn IsInUserAgentShadowRoot(self) -> bool {
        self.document
            .ContainingShadowRoot(self.index)
            .is_some_and(|root| {
                self.document.ShadowRootMode(root) == Some(DOMShadowRootMode::kUserAgent)
            })
    }
    pub fn isConnected(self) -> bool {
        self.document.IsConnectedToDocument(self.index)
    }

    // Element (element.h).

    pub fn Namespace(self) -> DOMNamespace {
        self.Data().Namespace()
    }
    /// Element::localName.
    pub fn LocalName(self) -> &'a str {
        self.Data().Name()
    }
    pub fn TagQName(self) -> &'a foundation::QualifiedName {
        self.Data().TagQName()
    }
    /// Element::HasTagName(QualifiedName) as (namespace, local name).
    pub fn HasTagName(self, namespace: DOMNamespace, local_name: &str) -> bool {
        self.Data().IsElement(local_name, namespace)
    }
    /// IsA<HTML{local_name}Element>.
    pub fn IsHTMLElement(self, local_name: &str) -> bool {
        self.Data().IsHTMLElement(local_name)
    }
    pub fn IsAnyHTMLElement(self) -> bool {
        self.IsElementNode() && self.Namespace() == DOMNamespace::kHTML
    }
    pub fn IsSVGElement(self) -> bool {
        self.IsElementNode() && self.Namespace() == DOMNamespace::kSVG
    }
    pub fn IsMathMLElement(self) -> bool {
        self.IsElementNode() && self.Namespace() == DOMNamespace::kMathML
    }
    /// Element::FastGetAttribute for a null-namespace attribute, without
    /// synchronizing a dirty style attribute (as FastGetAttribute does not).
    pub fn FastGetAttribute(self, local_name: &str) -> Option<&'a str> {
        self.Data()
            .FindAttributeWithoutUpdate(local_name)
            .map(|attribute| attribute.value.as_str())
    }
    pub fn FastHasAttribute(self, local_name: &str) -> bool {
        self.Data().FindAttributeWithoutUpdate(local_name).is_some()
    }
    /// Document::documentElement() == this.
    pub fn IsDocumentElement(self) -> bool {
        self.document.DocumentElement() == Some(self.index)
    }
    /// Document::body() == this.
    pub fn IsDocumentBody(self) -> bool {
        self.document.BodyElement() == Some(self.index)
    }
    /// Element::GetElementRareData.
    pub fn GetElementRareData(self) -> Option<&'a ElementRareData> {
        self.Data().GetElementRareData()
    }
    /// Element::EnsureElementRareData; only elements.
    pub fn EnsureElementRareData(self) -> &'a ElementRareData {
        self.Data().EnsureElementRareData()
    }

    // CharacterData (character_data.h).

    /// CharacterData::data.
    pub fn data(self) -> &'a str {
        self.Data().Data()
    }
    pub fn DataUTF16(self) -> &'a [u16] {
        self.document.CharacterDataUTF16Slice(self.index)
    }

    // Style (node.h GetComputedStyle; the ComputedStyle owner the Element
    // stores, which the LayoutObject shares).

    pub fn GetComputedStyle(self) -> Option<&'a ComputedStyle> {
        self.document
            .ResolvedStyleFor(self.index)
            .and_then(|style| style.ComputedStyle())
    }

    // Layout (node.h Node::GetLayoutObject, as the opaque slot layout_base
    // types).

    pub fn LayoutObjectSlot(self) -> &'a crate::element_rare_data::LayoutObjectSlot {
        self.Data().LayoutObjectSlot()
    }

    // Display locking (core/display_lock).

    /// Element::GetDisplayLockContext's ShouldLayoutChildren /
    /// ShouldPrePaintChildren / ShouldPaintChildren facts, read live; None
    /// when the element has no DisplayLockContext.
    pub fn DisplayLockContentState(self) -> Option<crate::node_layout_facts::ContentLockState> {
        if !self.IsElementNode() {
            return None;
        }
        self.document.DisplayLockContentState(self.index)
    }

    // Form controls, images and media (html/).

    /// HTMLFormControlElement::IsFormControlElement.
    pub fn IsFormControlElement(self) -> bool {
        self.document.IsFormControlElement(self.index)
    }
    /// HTMLInputElement::FormControlType as the normalized input type.
    pub fn InputType(self) -> Option<DOMInputType> {
        self.document.InputType(self.index)
    }
    pub fn IsHTMLImageElement(self) -> bool {
        self.IsHTMLElement("img")
    }
    pub fn IsHTMLFieldSetElement(self) -> bool {
        self.IsHTMLElement("fieldset")
    }
    pub fn IsHTMLBodyElement(self) -> bool {
        self.IsHTMLElement("body")
    }
    pub fn IsHTMLHtmlElement(self) -> bool {
        self.IsHTMLElement("html")
    }
    pub fn IsMediaElement(self) -> bool {
        self.document.IsMediaElement(self.index)
    }
    pub fn IsVideoElement(self) -> bool {
        self.document.IsVideoElement(self.index)
    }
    /// Element::RegionCaptureCropId (element_rare_data_vector.h).
    pub fn RegionCaptureCropId(self) -> Option<[u64; 2]> {
        self.Data().RegionCaptureCropId()
    }
}
