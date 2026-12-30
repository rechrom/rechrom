//! The generated interfaces of this area (`idl`): their registration
//! entries and bootstrap installation, the receiver brand checks (Blink's
//! WrapperTypeInfo check of the generated callbacks) and the selection of
//! each interface's native implementation. The facade registers
//! `INTERFACES`, splices `BOOTSTRAP_SOURCE` into the realm's DOM bootstrap
//! and, for a member a registered interface declares, calls `Dispatch` with
//! the declaring interface the receiver implements.

use dom::persistent_document::{DOMNamespace, DOMNodeType};
use dom::{DOMRangeHandle, Document};
use javascript::javascript_runtime::{HostResult, HostValue};
use webapi_bindings::idl::IDLOperation;

use crate::node_binding::NodeBinding;
pub use crate::node_binding::NodeBindingHost;
use crate::operations::DOMOperation;
use crate::range_binding::RangeBinding;

pub use crate::idl::{BOOTSTRAP_SOURCE, INTERFACES};

/// The brand check of node `index` for an interface the generated registry
/// does not hold (the original host protocol's interface names).
pub fn LegacyNodeImplements(document: &Document, index: usize, interface: &str) -> bool {
    let node = document.Node(index);
    match interface {
        "Node" => true,
        "Element" => node.Type() == DOMNodeType::kElement,
        "HTMLElement" => node.Type() == DOMNodeType::kElement && node.Namespace() == DOMNamespace::kHTML,
        "SVGElement" => crate::svg_element::AVAILABLE && node.Type() == DOMNodeType::kElement && node.Namespace() == DOMNamespace::kSVG,
        "MathMLElement" => node.Type() == DOMNodeType::kElement && node.Namespace() == DOMNamespace::kMathML,
        "Document" => node.Type() == DOMNodeType::kDocument,
        "DocumentFragment" => node.Type() == DOMNodeType::kDocumentFragment,
        "ShadowRoot" => document.ShadowHost(index).is_some(),
        "CharacterData" => crate::node::IsCharacterData(node.Type()),
        "ProcessingInstruction" => node.Type() == DOMNodeType::kProcessingInstruction,
        "DocumentType" => node.Type() == DOMNodeType::kDocumentType,
        "HTMLInputElement" => node.IsHTMLElement("input"),
        "HTMLFormElement" => node.IsHTMLElement("form"),
        "HTMLTextAreaElement" => node.IsHTMLElement("textarea"),
        "HTMLSelectElement" => node.IsHTMLElement("select"),
        "HTMLOptionElement" => node.IsHTMLElement("option"),
        "HTMLImageElement" => node.IsHTMLElement("img"),
        "HTMLTemplateElement" => node.IsHTMLElement("template"),
        "HTMLDivElement" => node.IsHTMLElement("div"),
        "HTMLLIElement" => node.IsHTMLElement("li"),
        "HTMLPreElement" => {
            matches!(node.Name(), "pre" | "listing" | "xmp") && node.IsHTMLElement(node.Name())
        }
        _ => false,
    }
}

/// The interfaces whose receivers are live ranges, not nodes.
pub fn IsRangeInterface(interface: &str) -> bool {
    matches!(interface, "Range" | "NodeRange" | "AbstractRange")
}

/// Whether node `index` implements the generated interface `interface`.
pub fn Implements(interface: &str, document: &Document, index: usize) -> bool {
    let node = document.Node(index);
    match interface {
        "Node" => true,
        "Element" => node.Type() == DOMNodeType::kElement,
        "CharacterData" => crate::node::IsCharacterData(node.Type()),
        "Text" => node.Type() == DOMNodeType::kText,
        "CDATASection" => node.IsCDATASection(),
        "Comment" => node.Type() == DOMNodeType::kComment,
        "ProcessingInstruction" => node.Type() == DOMNodeType::kProcessingInstruction,
        "DocumentType" => node.Type() == DOMNodeType::kDocumentType,
        "DocumentFragment" => node.Type() == DOMNodeType::kDocumentFragment,
        // shadow_root.idl is registered (the facade's brand checks ask this
        // area).
        "ShadowRoot" => document.ShadowHost(index).is_some(),
        "Document" => node.Type() == DOMNodeType::kDocument,
        // html_document.idl / xml_document.idl: the Document's class
        // (`DocumentInterfaceName`).
        "HTMLDocument" | "XMLDocument" => {
            node.Type() == DOMNodeType::kDocument && DocumentInterfaceName(document, index) == interface
        }
        // core/svg: every SVG-namespace element is an SVGElement; the
        // other element interfaces by the class SVGElementFactory creates
        // for its tag (svg_tag_names.json5) and their inheritance.
        _ if crate::svg_element::AVAILABLE && crate::svg_element::IsSVGElementInterface(interface) => {
            crate::svg_element::Implements(document, index, interface)
        }
        // core/mathml: every MathML-namespace element.
        "MathMLElement" => IsElementIn(node, DOMNamespace::kMathML),
        _ => false,
    }
}

fn IsElementIn(node: &dom::persistent_document::DOMNode, namespace: DOMNamespace) -> bool {
    node.Type() == DOMNodeType::kElement && node.Namespace() == namespace
}

/// A generated node member's answer, finished by the facade once its
/// document borrow is released.
pub enum NodeOperation {
    /// The member's result or its one mutation (`operations::Run`).
    Operation(DOMOperation),
    /// Element::setPointerCapture / releasePointerCapture /
    /// hasPointerCapture (element.cc:10091-10131): the facade asks the
    /// Page's pointer capture door and answers the call.
    PointerCapture {
        operation: crate::doors::PointerCaptureOperation,
        pointer_id: i32,
        element: u64,
    },
    /// A Document member run with the document borrow released
    /// (`node_binding::NodeRequest`): the facade answers the call.
    Deferred(crate::node_binding::NodeRequest),
}

fn Finish(binding: NodeBinding<'_>, result: Option<HostResult>) -> Option<NodeOperation> {
    let result = result?;
    // NotImplemented: the member stays with the facade's own dispatch.
    if !result.handled {
        return None;
    }
    if let Some(request) = binding.node_request {
        return Some(NodeOperation::Deferred(request));
    }
    if let Some((operation, pointer_id)) = binding.pointer_capture {
        return Some(NodeOperation::PointerCapture {
            operation,
            pointer_id,
            element: binding.receiver,
        });
    }
    Some(NodeOperation::Operation(match binding.mutation {
        // A member that raised after recording its mutation applies nothing.
        Some(mutation) if result.exception.is_none() && !IsException(&result.value) => {
            DOMOperation::Mutate {
                mutation,
                result,
                trace: true,
                catch_dom_exception: binding.catch_dom_exception,
            }
        }
        _ => DOMOperation::Done(result),
    }))
}

/// A DOMException record (`webapi_bindings::dom_exception`).
fn IsException(value: &HostValue) -> bool {
    matches!(value, HostValue::Record(fields) if fields.iter().any(|(key, _)| key == "exceptionName"))
}

/// Dispatch `member` of the generated interface `interface` on node `index`
/// (wrapper id `receiver`), which implements it. `None` when the interface
/// binds no such member natively. `host` is the facade's port for the
/// members that reach outside this area.
pub fn Dispatch(
    interface: &str,
    document: &Document,
    index: usize,
    receiver: u64,
    operation: IDLOperation,
    member: webapi_bindings::idl::IDLDispatchKey<'_>,
    arguments: &[HostValue],
    host: &dyn NodeBindingHost,
) -> Option<NodeOperation> {
    use crate::idl::*;
    let mut binding = NodeBinding::new(document, index, receiver, host);
    let result = match interface {
        "Node" => DispatchNodeAt(&mut binding, operation, member, arguments),
        "Element" => DispatchElementAt(&mut binding, operation, member, arguments),
        "CharacterData" => DispatchCharacterDataAt(&mut binding, operation, member, arguments),
        "Text" => DispatchTextAt(&mut binding, operation, member, arguments),
        "CDATASection" => DispatchCDATASectionAt(&mut binding, operation, member, arguments),
        "Comment" => DispatchCommentAt(&mut binding, operation, member, arguments),
        "ProcessingInstruction" => {
            DispatchProcessingInstructionAt(&mut binding, operation, member, arguments)
        }
        "DocumentType" => DispatchDocumentTypeAt(&mut binding, operation, member, arguments),
        "DocumentFragment" => DispatchDocumentFragmentAt(&mut binding, operation, member, arguments),
        "Document" => DispatchDocumentAt(&mut binding, operation, member, arguments),
        "ShadowRoot" => DispatchShadowRootAt(&mut binding, operation, member, arguments),
        // core/svg element interfaces (`svg_element`).
        _ if crate::svg_element::AVAILABLE && crate::svg_element::IsSVGElementInterface(interface) => {
            crate::svg_element::DispatchSVGElementInterface(
                &mut binding,
                interface,
                operation,
                member.name,
                arguments,
            )
        }
        _ => None,
    };
    Finish(binding, result)
}

/// The generated constructor of node interface `interface`
/// ([CallWith=Document]: the window's document creates the node).
pub fn Construct(interface: &str, document: &Document, arguments: &[HostValue]) -> Option<DOMOperation> {
    let root = document.Root();
    Dispatch(
        interface,
        document,
        root,
        document.Node(root).Id(),
        IDLOperation::Construct,
        webapi_bindings::idl::IDLDispatchKey::Named("constructor"),
        arguments,
        &crate::node_binding::NoNodeBindingHost,
    )
    .map(|operation| match operation {
        NodeOperation::Operation(operation) => operation,
        // No constructor captures a pointer.
        NodeOperation::PointerCapture { .. } | NodeOperation::Deferred(_) => {
            DOMOperation::Done(webapi_bindings::host_result::type_error("Illegal constructor"))
        }
    })
}

/// Dispatch `member` of the generated Range interfaces on the live range.
/// `ranges` resolves another Range wrapper id to its live range.
pub fn DispatchRange(
    document: &mut Document,
    range: &DOMRangeHandle,
    ranges: &dyn Fn(u64) -> Option<DOMRangeHandle>,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    use crate::idl::*;
    let mut binding = RangeBinding {
        document,
        range,
        ranges,
    };
    let result = DispatchRange_(&mut binding, operation, member, arguments)
        .or_else(|| DispatchNodeRange(&mut binding, operation, member, arguments))
        .or_else(|| DispatchAbstractRange(&mut binding, operation, member, arguments))?;
    result.handled.then_some(result)
}

#[allow(non_snake_case)]
fn DispatchRange_(
    binding: &mut RangeBinding<'_>,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    crate::idl::DispatchRange(binding, operation, member, arguments)
}

/// The class of the Document node `index` (DocumentInit::CreateDocument:
/// an HTML document is an HTMLDocument, an XML or SVG one an XMLDocument;
/// Document::Create, `new Document()`, the plain Document).
fn DocumentInterfaceName(document: &Document, index: usize) -> &'static str {
    use dom::persistent_document::DOMDocumentType;
    match document.CreatedDocumentType(index) {
        Some(DOMDocumentType::kHTML) => "HTMLDocument",
        Some(DOMDocumentType::kXML | DOMDocumentType::kSVG) => "XMLDocument",
        None => "Document",
    }
}

/// The wrapper interface of node `index` (Blink: the WrapperTypeInfo of
/// the node's C++ class selects its per-context prototype,
/// v8_per_context_data.cc:96-140): its node type's interface, an SVG or
/// MathML element's, and for an HTML element `html_interface` of its local
/// name (the HTML area's html_tag_names.json5 table, which the facade
/// passes: an area never names another).
pub fn WrapperInterfaceName(
    document: &Document,
    index: usize,
    html_interface: &dyn Fn(&str) -> &'static str,
    svg_dom: bool,
) -> &'static str {
    let node = document.Node(index);
    match node.Type() {
        DOMNodeType::kDocument => DocumentInterfaceName(document, index),
        DOMNodeType::kElement => match node.Namespace() {
            DOMNamespace::kHTML => html_interface(node.Name()),
            DOMNamespace::kSVG if crate::svg_element::AVAILABLE && svg_dom => {
                crate::svg_element::SVGInterfaceName(node.Name())
            }
            DOMNamespace::kSVG => "Element",
            DOMNamespace::kMathML => "MathMLElement",
            DOMNamespace::kNone => "Element",
        },
        DOMNodeType::kText if node.IsCDATASection() => "CDATASection",
        DOMNodeType::kText => "Text",
        DOMNodeType::kComment => "Comment",
        DOMNodeType::kProcessingInstruction => "ProcessingInstruction",
        DOMNodeType::kDocumentType => "DocumentType",
        DOMNodeType::kDocumentFragment if document.ShadowHost(index).is_some() => "ShadowRoot",
        DOMNodeType::kDocumentFragment => "DocumentFragment",
        _ => "Node",
    }
}
