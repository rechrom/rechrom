// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Blink Node/Element reads used by PendingInvalidations, StyleInvalidator and
// InvalidationSet::InvalidatesElement, read in place from the live
// style_contracts::style_document::StyleDocument (node = arena index). dom has no Blink-named method for
// these yet; each helper names the Blink method it stands for. Nothing is
// copied or retained between calls.

use style_contracts::style_document::StyleRelation;
use style_contracts::values::{CompatibilityMode, DOMAttribute, DOMNodeType};
use style_contracts::style_document::StyleDocument;
use foundation::AtomicString;

// cpp: third_party/blink/renderer/core/dom/node.h:405-407 IsElementNode
pub fn IsElementNode(document: &StyleDocument, node: usize) -> bool {
    document.Query(node).node.Type() == DOMNodeType::kElement
}

// cpp: third_party/blink/renderer/core/dom/document.h:3347-3349 IsDocumentNode
pub(crate) fn IsDocumentNode(document: &StyleDocument, node: usize) -> bool {
    document.Query(node).node.Type() == DOMNodeType::kDocument
}

// cpp: third_party/blink/renderer/core/dom/node.h:1450-1454
// Node::ParentOrShadowHostNode: a ShadowRoot's parent slot holds its host.
pub fn ParentOrShadowHostNode(document: &StyleDocument, node: usize) -> Option<usize> {
    document
        .Traverse(node, StyleRelation::Parent).First()
        .or_else(|| document.Traverse(node, StyleRelation::ShadowHost).First())
}

// cpp: third_party/blink/renderer/core/dom/element_traversal.h:718-725
// ElementTraversal::NextSibling(const Node&)
pub fn NextElementSibling(document: &StyleDocument, node: usize) -> Option<usize> {
    let mut next = document.Traverse(node, StyleRelation::NextSibling).First();
    while let Some(sibling) = next {
        if IsElementNode(document, sibling) {
            return Some(sibling);
        }
        next = document.Traverse(sibling, StyleRelation::NextSibling).First();
    }
    None
}

// cpp: third_party/blink/renderer/core/dom/element_traversal.h:96-98, 348-356
// ElementTraversal::FirstChild(const ContainerNode&)
pub fn FirstElementChild(document: &StyleDocument, node: usize) -> Option<usize> {
    document
        .Traverse(node, StyleRelation::Children).AsSlice()
        .iter()
        .copied()
        .find(|&child| IsElementNode(document, child))
}

// cpp: third_party/blink/renderer/core/dom/element.cc:4157-4162
// Element::LocalNameForSelectorMatching (the tag QualifiedName's local name).
pub(crate) fn LocalNameForSelectorMatching(document: &StyleDocument, element: usize) -> &AtomicString {
    document.Query(element).node.TagQName().LocalName()
}

// cpp: third_party/blink/renderer/core/dom/document.h:1121 Document::InQuirksMode.
// Quirks mode folds class tokens to ASCII lowercase (element.cc:3934-3955
// Element::ClassAttributeChanged, SpaceSplitString::kShouldFoldCase); the id
// is folded the same way for set matching, as the compiled sets store it.
pub(crate) fn InQuirksMode(document: &StyleDocument) -> bool {
    document.Query(document.Root()).DocumentInfo().mode == CompatibilityMode::kQuirks
}

// cpp: third_party/blink/renderer/core/dom/element.h:2886-2889
// Element::IdForStyleResolution (the raw id attribute value).
pub(crate) fn IdForStyleResolution(document: &StyleDocument, element: usize) -> Option<&str> {
    document
        .Query(element).node
        .FindAttribute("id")
        .map(|attribute| attribute.value.as_str())
}

// cpp: third_party/blink/renderer/core/dom/element.h:2913-2917 Element::ClassNames
// (the class attribute's SpaceSplitString tokens).
pub(crate) fn ClassNames(document: &StyleDocument, element: usize) -> std::str::SplitAsciiWhitespace<'_> {
    document
        .Query(element).node
        .FindAttribute("class")
        .map_or("", |attribute| attribute.value.as_str())
        .split_ascii_whitespace()
}

// cpp: third_party/blink/renderer/core/dom/element.cc:10188-10195 Element::ShadowPseudoId
pub(crate) fn ShadowPseudoId(document: &StyleDocument, element: usize) -> Option<&str> {
    document
        .Query(element).ShadowPseudoId()
        .filter(|pseudo| !pseudo.is_empty())
}

// cpp: third_party/blink/renderer/core/dom/element.h:2867-2872, 2882-2884
// Element::AttributesWithoutUpdate / HasAttributes
pub(crate) fn AttributesWithoutUpdate(document: &StyleDocument, element: usize) -> &[DOMAttribute] {
    document.Query(element).node.AttributesWithoutUpdate()
}

// cpp: third_party/blink/renderer/core/dom/element.cc:2194-2210
// Element::HasAttributeIgnoringNamespace (local-name comparison).
pub(crate) fn HasAttributeIgnoringNamespace(
    document: &StyleDocument,
    element: usize,
    name: &AtomicString,
) -> bool {
    AttributesWithoutUpdate(document, element)
        .iter()
        .any(|attribute| name.EqualsUtf8(&attribute.local_name))
}

// cpp: third_party/blink/renderer/core/dom/element.cc:12829-12836 Element::HasPart
// (a non-empty part attribute token list).
pub(crate) fn HasPart(document: &StyleDocument, element: usize) -> bool {
    document
        .Query(element).node
        .FindAttribute("part")
        .is_some_and(|attribute| attribute.value.split_ascii_whitespace().next().is_some())
}

// cpp: third_party/blink/renderer/core/dom/element.h:984-986 Element::GetComputedStyle
// / Node::GetComputedStyle != nullptr.
pub fn HasComputedStyle(document: &StyleDocument, element: usize) -> bool {
    document
        .Query(element).style
        .is_some_and(|style| !style.computed_style_owner.Get().is_null())
}

// cpp: core/style/computed_style_base.h (generated at build time; no
// checked-in source lines) ComputedStyle::HasSiblingFunctions, read on the element's computed style.
pub(crate) fn HasSiblingFunctions(document: &StyleDocument, element: usize) -> bool {
    document.Query(element).style.is_some_and(|style| {
        // The Persistent roots the style while the immutable document borrow
        // is held.
        unsafe { style.computed_style_owner.Get().as_ref() }
            .is_some_and(|style| style.HasSiblingFunctions())
    })
}
