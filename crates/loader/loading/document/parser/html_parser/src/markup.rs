// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Choose the destination and parser before DOM replaces any children.
use crate::{
    DOMParserEngine, HTMLFragmentParserEngine, IDOMParserEngine, IHTMLFragmentParserEngine,
    IMarkupParserEngine,
};
use dom::{
    dom_mutation::{DOMMutation, DOMMutationError, DOMMutationType},
    error::{DOMException, DOMExceptionKind},
    persistent_document::DOMNodeType,
    Document,
};

pub struct MarkupParserEngine {
    fragment: Box<dyn IHTMLFragmentParserEngine>,
    detached: Box<dyn IDOMParserEngine>,
}

impl MarkupParserEngine {
    pub fn new(
        fragment: Box<dyn IHTMLFragmentParserEngine>,
        detached: Box<dyn IDOMParserEngine>,
    ) -> Self {
        Self { fragment, detached }
    }
}

impl Default for MarkupParserEngine {
    fn default() -> Self {
        Self::new(
            Box::new(HTMLFragmentParserEngine),
            Box::new(DOMParserEngine::default()),
        )
    }
}

impl IMarkupParserEngine for MarkupParserEngine {
    fn Parse(
        &self,
        document: &mut Document,
        mutation: &DOMMutation,
    ) -> Result<(usize, usize), DOMMutationError> {
        if mutation.mutation_type == DOMMutationType::kParseFromString {
            let created = self.detached.ParseFromString(document, mutation)?;
            let index = created
                .Index(document)
                .filter(|&index| {
                    created.Id() == mutation.child_node_id
                        && document.Node(index).Type() == DOMNodeType::kDocument
                        && index != document.Root()
                })
                .ok_or(DOMException {
                    kind: DOMExceptionKind::LogicError,
                    message: "invalid DOMParser document",
                })?;
            return Ok((index, index));
        }
        let Some(mut target) = document.FindNodeById(mutation.target_node_id) else {
            return Err(DOMException {
                kind: DOMExceptionKind::InvalidArgument,
                message: "invalid innerHTML target",
            });
        };
        if !matches!(
            document.Node(target).Type(),
            DOMNodeType::kElement | DOMNodeType::kDocumentFragment
        ) {
            return Err(DOMException {
                kind: DOMExceptionKind::InvalidArgument,
                message: "invalid innerHTML target",
            });
        }
        // Range::createContextualFragment (Chromium core/dom/range.cc:1001-1054
        // at 6c1d401f): a new DocumentFragment target whose `source_node_id`
        // names the context element CreateContextualFragment parses with
        // (core/html/parser/fragment_parser.cc:285-331).
        let contextual = (mutation.source_node_id != 0
            && document.Node(target).Type() == DOMNodeType::kDocumentFragment
            && document.ShadowHost(target).is_none())
        .then(|| document.FindNodeById(mutation.source_node_id))
        .flatten();
        // cpp: ShadowRoot::SetInnerHTMLInternal supplies host() as the HTML
        // fragment context. A ShadowRoot itself has no element namespace.
        let context = contextual.unwrap_or_else(|| document.ShadowHost(target).unwrap_or(target));
        let context = document.NodeHandle(context);
        // Only a detached fragment from this arena may supply children.
        // Validate before normalizing a Range or replacing the target.
        let fragment = self
            .fragment
            .ParseFragment(document, context, &mutation.value)?
            .Index(document)
            .filter(|&index| {
                index != target
                    && document.Node(index).Type() == DOMNodeType::kDocumentFragment
                    && document.Node(index).Parent().is_none()
                    && document.ShadowHost(index).is_none()
                    && document.TemplateContents(target) != Some(index)
            })
            .ok_or(DOMException {
                kind: DOMExceptionKind::LogicError,
                message: "invalid parser fragment",
            })?;
        if contextual.is_some() {
            // fragment_parser.cc:314-328: pop <html> and <body> and remove
            // <head> (RemoveElementPreservingChildren), continuing with the
            // popped element's first child.
            let mut position = 0;
            loop {
                let Some(child) = document.Node(fragment).Children().get(position).copied() else {
                    break;
                };
                let node = document.Node(child);
                if node.IsHTMLElement("html")
                    || node.IsHTMLElement("head")
                    || node.IsHTMLElement("body")
                {
                    for grandchild in node.Children().to_vec() {
                        document.Remove(grandchild);
                        document.InsertBefore(fragment, grandchild, child);
                    }
                    document.Remove(child);
                } else {
                    position += 1;
                }
            }
        }
        if let Some(contents) = document.TemplateContents(target) {
            target = contents;
        }
        Ok((target, fragment))
    }
}
