//! The selected child cannot substitute a node from a different arena,
//! even when both documents allocated the same local id.
use layout as _;

use dom::{
    dom_mutation::{DOMMutation, DOMMutationError, DOMMutationType},
    persistent_document::{DOMDocumentType, DOMNamespace},
    Document, Node, DOM,
};
use html_parser::{
    DOMParserEngine, HTMLFragmentParserEngine, IDOMParserEngine, IHTMLFragmentParserEngine,
    IMarkupParserEngine, MarkupParserEngine,
};

struct Supplied(Node);

impl IHTMLFragmentParserEngine for Supplied {
    fn ParseFragment(&self, _: &mut Document, _: Node, _: &str) -> Result<Node, DOMMutationError> {
        Ok(self.0)
    }
}

impl IDOMParserEngine for Supplied {
    fn ParseFromString(&self, _: &mut Document, _: &DOMMutation) -> Result<Node, DOMMutationError> {
        Ok(self.0)
    }
}

#[test]
fn fragment_result_must_belong_to_the_target_arena() {
    let mut local = DOM::new();
    let mut remote = DOM::new();
    let document = local.GetDocumentMut();
    let other = remote.GetDocumentMut();
    let fragment = document.CreateDocumentFragment();
    let foreign = other.CreateDocumentFragment();
    let handle = other.NodeHandle(foreign);
    assert_eq!(document.Node(fragment).Id(), handle.Id());
    let target = document.CreateElementDefault(DOMNamespace::kHTML, "div".into());
    let mutation = DOMMutation {
        mutation_type: DOMMutationType::kSetInnerHTML,
        target_node_id: document.Node(target).Id(),
        ..Default::default()
    };
    for invalid in [handle, document.NodeHandle(target)] {
        let parser = MarkupParserEngine::new(
            Box::new(Supplied(invalid)),
            Box::new(DOMParserEngine::default()),
        );
        let error = parser.Parse(document, &mutation).unwrap_err();
        assert_eq!(error.message, "invalid parser fragment");
    }
}

#[test]
fn detached_document_must_match_the_reserved_id_in_the_same_arena() {
    let mut local = DOM::new();
    let mut remote = DOM::new();
    let document = local.GetDocumentMut();
    let other = remote.GetDocumentMut();
    let mutation = DOMMutation {
        mutation_type: DOMMutationType::kParseFromString,
        target_node_id: document.RootHandle().Id(),
        child_node_id: document.NextNodeId(),
        name: "text/html".into(),
        ..Default::default()
    };
    let created = document.CreateXMLDocument(DOMDocumentType::kHTML);
    let foreign = other.CreateXMLDocument(DOMDocumentType::kHTML);
    let wrong = document.CreateXMLDocument(DOMDocumentType::kHTML);
    let handle = other.NodeHandle(foreign);
    assert_eq!(document.Node(created).Id(), handle.Id());
    // Even the reserved ID must not publish a different MIME type.
    document.SetMimeType(created, "text/xml".into());
    for invalid in [
        handle,
        document.NodeHandle(wrong),
        document.NodeHandle(created),
    ] {
        let parser = MarkupParserEngine::new(
            Box::new(HTMLFragmentParserEngine),
            Box::new(Supplied(invalid)),
        );
        let error = parser.Parse(document, &mutation).unwrap_err();
        assert_eq!(error.message, "invalid DOMParser document");
    }
}

#[test]
fn detached_parsers_reject_foreign_targets_and_leave_navigation_installed() {
    use html_parser::{
        HTMLDocumentParserEngine, IHTMLDocumentParserEngine, IXMLParserEngine, XMLParserEngine,
    };
    let mut owner = DOM::new();
    let mut foreign = DOM::new();
    let document = owner.GetDocumentMut();
    let other = foreign.GetDocumentMut();
    let navigation = XMLParserEngine
        .CreateParser(document, document.RootHandle())
        .unwrap();
    let html = document.CreateXMLDocument(DOMDocumentType::kHTML);
    let remote = other.CreateXMLDocument(DOMDocumentType::kXML);
    let target = other.NodeHandle(remote);
    assert_eq!(document.Node(html).Id(), target.Id());
    assert!(HTMLDocumentParserEngine
        .ParseInto(document, target, &[])
        .is_err());
    assert!(XMLParserEngine.CreateParser(document, target).is_err());
    assert!(XMLParserEngine
        .CreateParser(document, document.NodeHandle(html))
        .is_err());
    let request =
        DOMMutation::ParseFromString(document, "application/xml", "<broken>".into(), None);
    let result = DOMParserEngine::default().ParseFromString(document, &request);
    if html_parser::document_parser::XML_PARSER.is_some() {
        let created = result.unwrap().Index(document).unwrap();
        let root = document.DocumentElementOf(created).unwrap();
        assert_eq!(
            document.Node(document.Node(root).Children()[0]).Name(),
            "parsererror"
        );
    } else {
        assert!(result.is_err());
        assert_eq!(document.NextNodeId(), request.child_node_id);
    }
    assert!(std::rc::Rc::ptr_eq(
        &document.GetDocumentParser().unwrap(),
        &navigation.Lifecycle()
    ));
    assert!(navigation.Lifecycle().IsParsing());
}
