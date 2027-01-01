use crate::{
    markup_accumulator::{CreateMarkup, MarkupDocument},
    ResolveUrls,
};
use dom::persistent_document::{DOMAttribute, DOMDocumentType};
use foundation::{AtomicString, QualifiedName};

fn Attribute(prefix: &str, local_name: &str, namespace_uri: &str, value: &str) -> DOMAttribute {
    DOMAttribute {
        prefix: prefix.into(),
        local_name: local_name.into(),
        namespace_uri: namespace_uri.into(),
        value: value.into(),
    }
}
fn Element(
    document: &mut dom::Document,
    prefix: &str,
    local_name: &str,
    namespace_uri: &str,
    attributes: Vec<DOMAttribute>,
) -> usize {
    document.CreateElementWithQualifiedName(
        dom::DOMNamespace::kNone,
        QualifiedName::new(
            AtomicString::from_str(prefix),
            AtomicString::from_str(local_name),
            AtomicString::from_str(namespace_uri),
        ),
        attributes,
    )
}
/// Previously non-HTML documents were rejected before the native serializer.
/// This single regression protects namespace context/prefix ownership and XML
/// metadata that HTML-only traversal silently discarded.
#[test]
fn xml_serialization_preserves_namespaces_and_native_metadata() {
    let mut owner = dom::DOM::new();
    let doc = owner.GetDocumentMut();
    let root = doc.Root();
    doc.SetDocumentType(root, DOMDocumentType::kXML);
    doc.SetXMLDeclaration("1.0", "UTF-8", Some(true), true);
    let doctype = doc.CreateDocumentType("root".into(), "public".into(), "system".into());
    let element = Element(
        doc,
        "",
        "root",
        "urn:root",
        vec![Attribute(
            "xmlns",
            "p",
            "http://www.w3.org/2000/xmlns/",
            "urn:one",
        )],
    );
    let first = Element(
        doc,
        "p",
        "first",
        "urn:one",
        vec![Attribute("", "value", "urn:attribute", "\t\n\r\"&")],
    );
    let second = Element(doc, "p", "second", "urn:two", Vec::new());
    let third = Element(doc, "p", "third", "urn:one", Vec::new());
    let cdata = doc.CreateCDATASection("<raw>&".into());
    let text = doc.CreateText("<escaped>&\u{a0}".into());
    doc.AppendChild(root, doctype);
    doc.AppendChild(root, element);
    for child in [first, second, third, cdata, text] {
        doc.AppendChild(element, child);
    }
    let doc = owner.GetDocument();
    assert_eq!(String::from_utf16(&CreateMarkup(&MarkupDocument(doc),doc.Root(),false,ResolveUrls::None)).unwrap(),
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><!DOCTYPE root PUBLIC \"public\" \"system\"><root xmlns=\"urn:root\" xmlns:p=\"urn:one\"><p:first xmlns:ns1=\"urn:attribute\" ns1:value=\"&#9;&#10;&#13;&quot;&amp;\"/><p:second xmlns:p=\"urn:two\"/><p:third/><![CDATA[<raw>&]]>&lt;escaped&gt;&amp;\u{a0}</root>");
}
