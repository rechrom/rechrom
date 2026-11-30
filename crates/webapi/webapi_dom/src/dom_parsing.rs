//! XMLSerializer, DOMParser and DOMImplementation (idl/xml_serializer.idl,
//! dom_parser.idl, dom_implementation.idl): Blink core/xml
//! xml_serializer.cc, dom_parser.cc and core/dom dom_implementation.cc at
//! 6c1d401fcca5.
//!
//! Their native owners live in the facade's wrapper store. Creating a
//! document or doctype is one `DOMMutation` the facade emits after its
//! borrow is released (`operations::Run`), as Document's other factories
//! are; parsing a string into a new document is the Page's HTML parser,
//! reached through `DOMParserHost`.

use std::rc::Rc;

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::persistent_document::DOMNodeType;
use dom::Document;
use foundation::{AtomicString, QualifiedName};
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

use crate::idl::*;
use crate::operations::DOMOperation;
use crate::wrappers::{DOMWrapperStore, NativeOf};

const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS_NAMESPACE: &str = "http://www.w3.org/2000/xmlns/";

// --------------------------------------------------------- XMLSerializer

/// XMLSerializer (xml_serializer.h) has no state.
pub struct XMLSerializerOwner;

/// One generated XMLSerializer member on wrapper `receiver` (0 for the
/// constructor).
pub struct XMLSerializerBinding<'a> {
    pub document: &'a Document,
    pub store: &'a dyn DOMWrapperStore,
    pub receiver: u64,
}

impl XMLSerializerImpl for XMLSerializerBinding<'_> {
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        Ok(self.store.Wrap("XMLSerializer", Rc::new(XMLSerializerOwner)))
    }

    // cpp: xml_serializer.cc XMLSerializer::serializeToString:
    // MarkupAccumulator(kXml).SerializeNodes(root, kIncludeNode). The
    // area's serializer is `serialization::SerializeNode` (the markup the
    // hand-written XMLSerializer returned).
    fn serializeToString(&mut self, root: HostObjectRef) -> IDLResult<DOMString> {
        NativeOf::<XMLSerializerOwner>(self.store, self.receiver)?;
        let index = self
            .document
            .FindNodeById(root.id)
            .ok_or_else(|| IDLException::TypeError("parameter 1 is not of type 'Node'.".into()))?;
        let mut output = String::new();
        crate::serialization::SerializeNode(self.document, index, &mut output);
        Ok(DOMString::Text(output))
    }
}

// ------------------------------------------------------------- DOMParser

/// DOMParser (dom_parser.h): its window is the facade's.
pub struct DOMParserOwner;

/// The facade's half of DOMParser::parseFromString (dom_parser.cc).
pub trait DOMParserHost {
    /// TrustedTypesCheckForHTML(str, window, "DOMParser",
    /// "parseFromString"): the compliant string of a (DOMString or
    /// TrustedHTML) value, or the Trusted Types exception.
    fn CompliantHTML(&mut self, value: &HostValue) -> IDLResult<String>;
    /// DOMParser::ParseFromStringWithoutTrustedTypes: a new Document of
    /// MIME type `mime` with the window's URL, declarative shadow roots
    /// disallowed and IsDOMParserDocument set, whose content is `markup`
    /// (Document::SetContentFromDOMParser); its wrapper.
    fn ParseFromString(&mut self, markup: &str, mime: &str) -> IDLResult<HostObjectRef>;
}

/// One generated DOMParser member on wrapper `receiver` (0 for the
/// constructor).
pub struct DOMParserBinding<'a> {
    pub store: &'a dyn DOMWrapperStore,
    pub host: &'a mut dyn DOMParserHost,
    pub receiver: u64,
}

impl DOMParserImpl for DOMParserBinding<'_> {
    // cpp: dom_parser.cc DOMParser::DOMParser(ScriptState*).
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        Ok(self.store.Wrap("DOMParser", Rc::new(DOMParserOwner)))
    }

    // cpp: dom_parser.cc DOMParser::parseFromString.
    fn parseFromString(&mut self, markup: HostValue, r#type: SupportedType) -> IDLResult<HostObjectRef> {
        NativeOf::<DOMParserOwner>(self.store, self.receiver)?;
        let compliant = self.host.CompliantHTML(&markup)?;
        self.host.ParseFromString(&compliant, r#type.AsStr())
    }
}

// ----------------------------------------------------- DOMImplementation

/// DOMImplementation (dom_implementation.h): its Document (document_).
pub struct DOMImplementationOwner {
    document: u64,
}

/// Document::implementation ([SameObject]; document.cc): the facade caches
/// the one wrapper per Document and calls this once.
pub fn CreateDOMImplementation(store: &dyn DOMWrapperStore, document: u64) -> HostObjectRef {
    store.Wrap("DOMImplementation", Rc::new(DOMImplementationOwner { document }))
}

/// One generated DOMImplementation member on wrapper `receiver`. A factory
/// records the one `DOMMutation` that allocates the new node.
pub struct DOMImplementationBinding<'a> {
    pub document: &'a Document,
    pub owner: Rc<DOMImplementationOwner>,
    pub(crate) mutation: Option<DOMMutation>,
}

// cpp: dom_implementation.cc:37-48 IsValidDoctypeName: no ASCII
// whitespace, U+0000 NULL or U+003E (>).
fn IsValidDoctypeName(name: &str) -> bool {
    !name
        .chars()
        .any(|c| c == '\0' || c == '>' || matches!(c, '\t' | '\n' | '\u{c}' | '\r' | ' '))
}

// DOM "valid namespace prefix": at least one code point, no ASCII
// whitespace, U+0000 NULL, U+002F (/) or U+003E (>).
fn IsValidNamespacePrefix(prefix: &str) -> bool {
    !prefix.is_empty()
        && !prefix
            .chars()
            .any(|c| matches!(c, '\0' | '/' | '>' | '\t' | '\n' | '\u{c}' | '\r' | ' '))
}

// DOM "valid element local name" (the rule Document::ParseQualifiedName
// applies at the pinned revision; dom::custom_elements cites the same).
fn IsValidElementLocalName(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if first.is_ascii_alphabetic() {
        return !name
            .chars()
            .any(|c| matches!(c, '\0' | '/' | '>' | '\t' | '\n' | '\u{c}' | '\r' | ' '));
    }
    if !(first == ':' || first == '_' || first as u32 >= 0x80) {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ':' | '_') || c as u32 >= 0x80)
}

/// Document::CreateQualifiedName (document.cc): ParseQualifiedName, then
/// HasValidNamespaceForElements. `namespace` is empty for null.
fn CreateQualifiedName(namespace: &str, qualified_name: &str) -> IDLResult<(String, String)> {
    let (prefix, local_name) = match qualified_name.split_once(':') {
        Some((prefix, local_name)) => (prefix, local_name),
        None => ("", qualified_name),
    };
    let valid = if prefix.is_empty() && !qualified_name.contains(':') {
        IsValidElementLocalName(local_name)
    } else {
        IsValidNamespacePrefix(prefix) && IsValidElementLocalName(local_name)
    };
    if !valid {
        return Err(IDLException::DOM(
            "InvalidCharacterError",
            format!("The qualified name provided ('{qualified_name}') contains an invalid character."),
        ));
    }
    // Document::HasValidNamespaceForElements (document.cc).
    let namespace_valid = !(!prefix.is_empty() && namespace.is_empty())
        && !(prefix == "xml" && namespace != XML_NAMESPACE)
        && !((prefix == "xmlns" || (prefix.is_empty() && local_name == "xmlns"))
            && namespace != XMLNS_NAMESPACE)
        && !(namespace == XMLNS_NAMESPACE && prefix != "xmlns" && local_name != "xmlns");
    if !namespace_valid {
        return Err(IDLException::DOM(
            "NamespaceError",
            format!(
                "The namespace URI provided ('{namespace}') is not valid for the qualified name provided ('{qualified_name}')."
            ),
        ));
    }
    Ok((prefix.into(), local_name.into()))
}

impl DOMImplementationBinding<'_> {
    fn OwnerDocument(&self) -> u64 {
        self.owner.document
    }

    fn Allocate(&mut self, mutation: DOMMutation) -> HostObjectRef {
        let id = mutation.child_node_id;
        self.mutation = Some(mutation);
        HostObjectRef { id }
    }
}

impl DOMImplementationImpl for DOMImplementationBinding<'_> {
    // cpp: dom_implementation.cc:56-76 createDocumentType.
    fn createDocumentType(
        &mut self,
        qualified_name: DOMString,
        public_id: DOMString,
        system_id: DOMString,
    ) -> IDLResult<HostObjectRef> {
        let name = qualified_name.ToText();
        if !IsValidDoctypeName(&name) {
            return Err(IDLException::DOM(
                "InvalidCharacterError",
                format!("The provided doctype name ('{name}') contains an invalid character."),
            ));
        }
        let mutation = DOMMutation {
            mutation_type: DOMMutationType::kCreateDocumentType,
            target_node_id: self.OwnerDocument(),
            child_node_id: self.document.NextNodeId(),
            name,
            value: public_id.ToText(),
            namespace_uri: system_id.ToText(),
            ..Default::default()
        };
        Ok(self.Allocate(mutation))
    }

    // cpp: dom_implementation.cc:78-107 createDocument.
    fn createDocument(
        &mut self,
        namespace_uri: Option<DOMString>,
        qualified_name: DOMString,
        doctype: Option<HostObjectRef>,
    ) -> IDLResult<HostObjectRef> {
        let namespace = namespace_uri.map(|n| n.ToText()).unwrap_or_default();
        let qualified_name = qualified_name.ToText();
        let element = if qualified_name.is_empty() {
            None
        } else {
            let (prefix, local_name) = CreateQualifiedName(&namespace, &qualified_name)?;
            let atom = |text: &str| {
                if text.is_empty() {
                    AtomicString::default()
                } else {
                    AtomicString::from_str(text)
                }
            };
            Some(QualifiedName::new(atom(&prefix), atom(&local_name), atom(&namespace)))
        };
        let doctype = match doctype {
            None => 0,
            Some(doctype) => {
                let index = self.document.FindNodeById(doctype.id).ok_or_else(|| {
                    IDLException::TypeError("parameter 3 is not of type 'DocumentType'.".into())
                })?;
                if self.document.Node(index).Type() != DOMNodeType::kDocumentType {
                    return Err(IDLException::TypeError(
                        "parameter 3 is not of type 'DocumentType'.".into(),
                    ));
                }
                // The DOM mutation appends a parentless doctype only (see
                // dom_mutation.rs kCreateXMLDocument).
                if self.document.Node(index).Parent().is_some() {
                    return Err(IDLException::NotImplemented);
                }
                doctype.id
            }
        };
        let mutation = DOMMutation {
            mutation_type: DOMMutationType::kCreateXMLDocument,
            target_node_id: self.OwnerDocument(),
            child_node_id: self.document.NextNodeId(),
            namespace_uri: namespace,
            qualified_name: element,
            source_node_id: doctype,
            ..Default::default()
        };
        Ok(self.Allocate(mutation))
    }

    // cpp: dom_implementation.cc:109-136 createHTMLDocument (the DOM
    // owner's PersistentDocument::CreateHTMLDocument builds the same tree).
    fn createHTMLDocument(&mut self, title: Option<DOMString>) -> IDLResult<HostObjectRef> {
        let mutation = DOMMutation {
            mutation_type: DOMMutationType::kCreateDocument,
            target_node_id: self.OwnerDocument(),
            child_node_id: self.document.NextNodeId(),
            bool_value: title.is_some(),
            value: title.map(|title| title.ToText()).unwrap_or_default(),
            ..Default::default()
        };
        Ok(self.Allocate(mutation))
    }

    // dom_implementation.idl: "useless; always returns true".
    fn hasFeature(&mut self) -> IDLResult<bool> {
        Ok(true)
    }
}

// ----------------------------------------------------------------- dispatch

/// Whether `interface` is one of this module's interfaces.
pub fn IsDOMParsing(interface: &str) -> bool {
    matches!(interface, "XMLSerializer" | "DOMParser" | "DOMImplementation")
}

/// Dispatch one generated XMLSerializer / DOMParser / DOMImplementation
/// member on wrapper `receiver` (0 for a constructor). A
/// DOMImplementation factory answers `DOMOperation::Mutate` for the facade
/// to emit after releasing its document borrow.
#[allow(clippy::too_many_arguments)]
pub fn DispatchDOMParsing(
    document: &Document,
    store: &dyn DOMWrapperStore,
    parser: &mut dyn DOMParserHost,
    interface: &str,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<DOMOperation> {
    let done = |result: Option<HostResult>| result.map(DOMOperation::Done);
    match interface {
        "XMLSerializer" => {
            let mut binding = XMLSerializerBinding {
                document,
                store,
                receiver,
            };
            done(DispatchXMLSerializer(&mut binding, operation, member, arguments))
        }
        "DOMParser" => {
            let mut binding = DOMParserBinding {
                store,
                host: parser,
                receiver,
            };
            done(DispatchDOMParser(&mut binding, operation, member, arguments))
        }
        "DOMImplementation" => {
            let owner = match NativeOf::<DOMImplementationOwner>(store, receiver) {
                Ok(owner) => owner,
                Err(error) => return Some(DOMOperation::Done(error.IntoHostResult())),
            };
            let mut binding = DOMImplementationBinding {
                document,
                owner,
                mutation: None,
            };
            let result = DispatchDOMImplementation(&mut binding, operation, member, arguments)?;
            Some(match binding.mutation {
                Some(mutation) if result.exception.is_none() && result.thrown.is_none() => {
                    DOMOperation::Mutate {
                        mutation,
                        result,
                        trace: true,
                        catch_dom_exception: false,
                    }
                }
                _ => DOMOperation::Done(result),
            })
        }
        _ => None,
    }
}
