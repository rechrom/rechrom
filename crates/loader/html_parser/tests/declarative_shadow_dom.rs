// Link the Rust layout destructor boundary retained by DOM.
use layout as _;

use dom::persistent_document::{DOMNamespace, DOMShadowRootMode, DOM};
use html_parser::html_parser::{
    ParseDeclarativeShadowRoots, ParseHTML, ParseHTMLFragment,
    ParseHTMLFragmentWithDeclarativeShadowRoots,
};

fn find(document: &dom::Document, node: usize, name: &str) -> Option<usize> {
    if document.Node(node).IsHTMLElement(name) {
        return Some(node);
    }
    document
        .Node(node)
        .Children()
        .iter()
        .find_map(|&child| find(document, child, name))
}

// html_construction_site.cc:1073-1165 InsertHTMLTemplateElement: a valid
// `<template shadowrootmode>` becomes its parent's shadow root and is never
// inserted into the light tree; an invalid one stays an ordinary template.
#[test]
fn document_parser_attaches_declarative_shadow_roots() {
    let tree = ParseHTML(
        "<!doctype html><body><my-el><template shadowrootmode=open shadowrootserializable>\
         <span>shadow</span></template><b>light</b></my-el>\
         <div><template shadowrootmode=bogus>x</template></div>",
    );
    let document = tree.GetDocument();
    let host = find(document, document.Root(), "my-el").expect("host");
    let children = document.Node(host).Children();
    assert_eq!(children.len(), 1);
    assert!(document.Node(children[0]).IsHTMLElement("b"));
    let root = document.ShadowRoot(host).expect("declarative shadow root");
    assert_eq!(document.ShadowRootMode(root), Some(DOMShadowRootMode::kOpen));
    assert!(document.IsDeclarativeShadowRoot(root));
    assert!(document.ShadowRootSerializable(root));
    assert!(!document.ShadowRootClonable(root));
    assert!(document
        .Node(document.Node(root).Children()[0])
        .IsHTMLElement("span"));

    let div = find(document, document.Root(), "div").expect("div");
    assert!(document.ShadowRoot(div).is_none());
    assert!(document
        .Node(document.Node(div).Children()[0])
        .IsHTMLElement("template"));
}

// fragment_parser.cc:79-90: innerHTML (kDontParse) keeps the template;
// setHTMLUnsafe (kParse) attaches the declarative shadow root.
#[test]
fn fragment_parser_includes_declarative_shadow_roots_only_when_allowed() {
    let mut tree = DOM::new();
    let document = tree.GetDocumentMut();
    let context = document.CreateElement(DOMNamespace::kHTML, "div".to_owned(), Vec::new());
    let context_node = document.Node(context).clone();
    let markup = "<my-el><template shadowrootmode=closed><i>s</i></template></my-el>";

    let inner = ParseHTMLFragment(document, &context_node, markup);
    let host = document.Node(inner).Children()[0];
    assert!(document.ShadowRoot(host).is_none());
    assert!(document
        .Node(document.Node(host).Children()[0])
        .IsHTMLElement("template"));

    let fragment = ParseHTMLFragmentWithDeclarativeShadowRoots(
        document,
        &context_node,
        markup,
        ParseDeclarativeShadowRoots::kParse,
    );
    let host = document.Node(fragment).Children()[0];
    assert!(document.Node(host).Children().is_empty());
    let root = document.ShadowRoot(host).expect("declarative shadow root");
    assert_eq!(document.ShadowRootMode(root), Some(DOMShadowRootMode::kClosed));
}
