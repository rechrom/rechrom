//! Document interface reads (Blink core/dom/document.cc), moved from the
//! document arm of `DOMJavaScriptBindings::get` in
//! crates/script/webapi/webapi/src/dom_bindings.rs. `activeElement` and
//! `currentScript` read binding/frame state and stay in the facade.

use dom::persistent_document::{DOMNode, DOMNodeType};
use dom::Document;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue, JavaScriptNull};
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use webapi_bindings::host_result::{type_error, value};

use crate::node::NodeReference;
use crate::operations::DOMOperation;

/// Document attribute getters for the Document node `index` (wrapper id
/// `receiver`). `None` for other nodes and members.
// cpp: webapi/dom_bindings.cc:360-388
pub fn GetDocumentAttribute(
    document: &Document,
    index: usize,
    receiver: u64,
    node: &DOMNode,
    member: &str,
) -> Option<HostResult> {
    if node.Type() != DOMNodeType::kDocument {
        return None;
    }
    Some(match member {
        "location" | "cookie" if !document.HasDOMWindow() && index == document.Root() => {
            value(if member == "location" {
                HostValue::Null(JavaScriptNull)
            } else {
                HostValue::String(String::new())
            })
        }
        "URL" | "documentURI" => value(HostValue::String(document.URLForBinding(index).to_owned())),
        "domain" => value(HostValue::String(if document.HasDOMWindow() {
            document.SecurityContext().Origin().Domain()
        } else {
            String::new()
        })),
        "readyState" => value(HostValue::String(document.ReadyState().Name().into())),
        "defaultView" => value(
            if document.HasDOMWindow() && receiver == document.Node(document.Root()).Id() {
                HostValue::Object(HostObjectRef { id: 0 })
            } else {
                HostValue::Null(JavaScriptNull)
            },
        ),
        "fullscreenEnabled" => value(HostValue::Boolean(true)),
        "fullscreen" => value(HostValue::Boolean(document.HasFullscreenElements())),
        "fullscreenElement" => NodeReference(document, document.FullscreenElement()),
        "documentElement" | "scrollingElement" | "head" | "body" => {
            let root = node
                .Children()
                .iter()
                .copied()
                .find(|&child| document.Node(child).Type() == DOMNodeType::kElement);
            // Documents produced by this browser currently use the
            // standards-mode scrolling model: the root element owns the
            // viewport scroll offset.
            if member == "documentElement" || member == "scrollingElement" {
                return Some(NodeReference(document, root));
            }
            if let Some(root) = root {
                for &child in document.Node(root).Children() {
                    if document.Node(child).IsHTMLElement(member)
                        || (member == "body" && document.Node(child).IsHTMLElement("frameset"))
                    {
                        return Some(NodeReference(document, Some(child)));
                    }
                }
            }
            NodeReference(document, None)
        }
        _ => return None,
    })
}

// Document methods (Blink core/dom/document.cc, tree_scope.cc), moved from
// the `call` arms of `DOMJavaScriptBindings`; dispatched by
// `crate::operations`.

/// Document::importNode (and the binding's pre-conversion validity probe).
pub fn ImportNode(
    document: &Document,
    index: usize,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> DOMOperation {
    if document.Node(index).Type() != DOMNodeType::kDocument {
        return type_error("importNode requires a document receiver").into();
    }
    let Some(HostValue::Object(source)) = arguments.first() else {
        return type_error("importNode requires a Node").into();
    };
    let Some(source_index) = document.FindNodeById(source.id) else {
        return type_error("importNode requires a Node").into();
    };
    let supported = document.Node(source_index).Type() != DOMNodeType::kDocument
        && document.ShadowHost(source_index).is_none();
    if member == "__validateImportNode" {
        return value(HostValue::Boolean(supported)).into();
    }
    if !supported {
        return type_error("Document and ShadowRoot nodes cannot be imported").into();
    }
    let mutation = DOMMutation {
        mutation_type: DOMMutationType::kImportNode,
        target_node_id: receiver,
        source_node_id: source.id,
        child_node_id: document.NextNodeId(),
        bool_value: matches!(arguments.get(1), Some(HostValue::Boolean(true))),
        ..Default::default()
    };
    let id = mutation.child_node_id;
    DOMOperation::Mutate(mutation, value(HostValue::Object(HostObjectRef { id })))
}

/// Document::createElement / createElementNS / createTextNode /
/// createComment / createDocumentFragment. The node's owner document
/// allocates the new node id the wrapper is returned for.
// cpp: webapi/dom_bindings.cc:861-883
/// Document::createElement(`local_name`) on the document of `owner`, as
/// the mutation that creates it (CustomElementDefinition::
/// CreateElementForConstructor's element), or the exception it raises.
pub fn CreateElementMutation(owner: &std::cell::RefCell<dom::DOM>, local_name: &str) -> Result<DOMMutation, HostResult> {
    let owner = owner.borrow();
    let document = owner.GetDocument();
    let root = document.Root();
    let root_id = document.Node(root).Id();
    match CreateNode(document, root, root_id, "createElement", &[HostValue::String(local_name.into())]) {
        DOMOperation::Mutate { mutation, .. } => Ok(mutation),
        DOMOperation::Done(result) => Err(result),
    }
}

pub fn CreateNode(
    document: &Document,
    index: usize,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> DOMOperation {
    let node = document.Node(index);
    let mut mutation = DOMMutation {
        mutation_type: DOMMutationType::kCreateElement,
        target_node_id: if node.Type() == DOMNodeType::kDocument {
            receiver
        } else {
            node.OwnerDocumentNode().unwrap().Id()
        },
        child_node_id: document.NextNodeId(),
        ..Default::default()
    };
    match member {
        "createTextNode" | "createComment" => {
            mutation.mutation_type = if member == "createTextNode" {
                DOMMutationType::kCreateText
            } else {
                DOMMutationType::kCreateComment
            };
            match arguments.first() {
                Some(HostValue::String(text)) => mutation.value = text.clone(),
                Some(HostValue::String16(units)) => {
                    mutation.value = String::from_utf16_lossy(units);
                    mutation.utf16_value = Some(units.clone());
                }
                _ => {}
            }
        }
        "createDocumentFragment" => mutation.mutation_type = DOMMutationType::kCreateFragment,
        _ => {
            let Some(HostValue::String(name)) =
                arguments.get(usize::from(member == "createElementNS"))
            else {
                return type_error("element name is required").into();
            };
            if name.is_empty() {
                return type_error("element name is required").into();
            }
            mutation.is_value =
                match arguments.get(if member == "createElementNS" { 2 } else { 1 }) {
                    Some(HostValue::String16(value)) => Some(value.clone()),
                    Some(HostValue::String(value)) => {
                        Some(value.encode_utf16().collect::<Vec<_>>().into())
                    }
                    _ => None,
                };
            mutation.name = if member == "createElement" {
                name.to_ascii_lowercase()
            } else {
                name.clone()
            };
            if member == "createElementNS" {
                mutation.bool_value = true;
                if let Some(HostValue::String(ns)) = arguments.first() {
                    mutation.namespace_uri = ns.clone();
                }
                if let Some((prefix, local_name)) = crate::dom_parsing::SplitQualifiedName(name) {
                    mutation.prefix = prefix.into();
                    mutation.name = local_name.into();
                }
            }
        }
    }
    let id = mutation.child_node_id;
    DOMOperation::Mutate(mutation, value(HostValue::Object(HostObjectRef { id })))
}

/// NonElementParentNode::getElementById (TreeScope::getElementById).
// cpp: webapi/dom_bindings.cc:950-962
pub fn GetElementById(document: &Document, index: usize, arguments: &[HostValue]) -> DOMOperation {
    if !matches!(
        document.Node(index).Type(),
        DOMNodeType::kDocument | DOMNodeType::kDocumentFragment
    ) {
        return type_error("getElementById requires a document or fragment receiver").into();
    }
    let Some(HostValue::String(id)) = arguments.first() else {
        return type_error("getElementById requires a string").into();
    };
    NodeReference(document, document.FindElementByIdInTreeScope(index, id)).into()
}

/// The Document's parser door slot (`doors::DocumentParserDoor`), installed
/// by the script runner that owns the document's parsers.
pub type DocumentParserSlot =
    std::cell::RefCell<Option<Box<dyn crate::doors::DocumentParserDoor>>>;

/// IsA<HTMLDocument>(this) (document.cc:3777,4277,4820), for the Document
/// node `receiver`: an XML Document (including SVGDocument) is rejected.
pub(crate) fn IsHTMLDocument(document: &Document, receiver: u64) -> bool {
    document
        .FindNodeById(receiver)
        .is_some_and(|index| {
            document.DocumentType(index) == dom::persistent_document::DOMDocumentType::kHTML
        })
}

fn InvalidState(message: &'static str) -> HostResult {
    crate::dom_exception::ThrowDOMException(&dom::error::DOMException {
        kind: dom::error::DOMExceptionKind::InvalidStateError,
        message,
    })
}

/// Whether `receiver` is the Document whose parser the door drives: the
/// frame's Document (the arena root). A Document created by
/// DOMImplementation lives in the same arena without a parser host.
fn IsParserHostDocument(document: &Document, receiver: u64) -> bool {
    document.Node(document.Root()).Id() == receiver
}

/// Document.write / writeln (document.idl, DOMString... text) on the
/// Document `receiver`: Document::write(isolate, text) concatenates the
/// arguments, writeln appends a newline (document.cc:4892-4931), and
/// Document::write(text, entered_window) (document.cc:4814-4890) inserts
/// the markup at the parser's insertion point, opening the Document first
/// when it has none (a destructive write), inside the document-write and
/// script frame-owner creation scopes.
#[allow(clippy::too_many_arguments)]
pub fn DocumentWrite(
    document: &std::cell::RefCell<dom::DOM>,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
    parser: &DocumentParserSlot,
    emit: &mut dyn FnMut(&DOMMutation),
    remove_all_event_listeners: &mut dyn FnMut(),
) -> HostResult {
    // document.cc:4820-4825 rejects XML before requesting a parser
    // insertion point (including SVGDocument).
    if !IsHTMLDocument(document.borrow().GetDocument(), receiver) {
        return InvalidState("Only HTML documents support write().");
    }
    let mut markup = String::new();
    for argument in arguments {
        match argument {
            HostValue::String(text) => markup.push_str(text),
            HostValue::String16(units) => markup.push_str(&String::from_utf16_lossy(units)),
            _ => return webapi_bindings::host_result::type_error("document.write requires strings"),
        }
    }
    if member == "writeln" {
        markup.push('\n');
    }
    if !IsParserHostDocument(document.borrow().GetDocument(), receiver) {
        // A Document without a frame or parser host (DOMImplementation's)
        // would get its own script-created parser here; that parser is not
        // hosted yet.
        return crate::dom_exception::ThrowDOMException(&dom::error::DOMException {
            kind: dom::error::DOMExceptionKind::NotSupportedError,
            message: "write() on a Document without a browsing context is not supported.",
        });
    }
    // document.cc:4844-4845.
    if document.borrow().GetDocument().IgnoreOpensAndWritesForAbort() {
        return HostResult::default();
    }
    // document.cc:4847-4856: NestingLevelIncrementer and the recursion guard.
    let _write_scope = document.borrow().GetDocument().EnterDocumentWrite();
    if document.borrow().GetDocument().UpdateWriteRecursionIsTooDeep() {
        return HostResult::default();
    }
    let _frame_creation_context = document
        .borrow()
        .GetDocument()
        .EnterFrameOwnerCreationContext(dom::frame_owner_loading::FrameOwnerCreationContext::Script);
    // document.cc:4858-4879.
    let has_insertion_point = parser
        .borrow()
        .as_ref()
        .is_some_and(|parser| parser.HasInsertionPoint());
    if !has_insertion_point {
        if document.borrow().GetDocument().IgnoreDestructiveWrite() {
            // The console warning "It isn't possible to write into a
            // document from an asynchronously-loaded external script unless
            // it is explicitly opened." (document.cc:4862-4868) is not
            // routed to the console yet.
            return HostResult::default();
        }
        if document.borrow().GetDocument().IgnoreOpensDuringUnload() {
            return HostResult::default();
        }
        // open(entered_window, ASSERT_NO_EXCEPTION) (document.cc:4878).
        // The HTML check already passed; what open() can still raise here is
        // the missing parser host, a DOMException record.
        let opened = DocumentOpen(document, receiver, parser, emit, remove_all_event_listeners);
        if opened.exception.is_some() || matches!(opened.value, HostValue::Record(_)) {
            return opened;
        }
    }
    // document.cc:4881-4889: parser_->insert(text). open() may have
    // returned without a parser (an executing parser script, an unload
    // or abort guard), where Blink's DCHECK(parser_) holds by construction.
    let mut parser = parser.borrow_mut();
    match parser.as_mut() {
        Some(parser) if parser.HasInsertionPoint() => {
            parser.Insert(&markup);
            HostResult::default()
        }
        _ => HostResult::default(),
    }
}

/// Document.open(optional type, optional replace) (document.idl;
/// document.cc:4247-4256 -> Document::open(entered_window) ->
/// Document::open(), document.cc:3773-4018), the document open steps on
/// the frame's Document `receiver`. The entered window is this Document's
/// Window (the bindings serve one realm), so the same-origin check and the
/// URL / cookie-URL / sandbox inheritance of document.cc:3792-3933 are
/// identity steps here.
pub fn DocumentOpen(
    document: &std::cell::RefCell<dom::DOM>,
    receiver: u64,
    parser: &DocumentParserSlot,
    emit: &mut dyn FnMut(&DOMMutation),
    remove_all_event_listeners: &mut dyn FnMut(),
) -> HostResult {
    {
        let owner = document.borrow();
        let d = owner.GetDocument();
        // document.cc:3775-3781.
        if !IsHTMLDocument(d, receiver) {
            return InvalidState("Only HTML documents support open().");
        }
        // throw_on_dynamic_markup_insertion_count_ (document.cc:3783-3790)
        // is raised by custom element constructors, which do not raise it
        // yet.
        if !IsParserHostDocument(d, receiver) || parser.borrow().is_none() {
            return crate::dom_exception::ThrowDOMException(&dom::error::DOMException {
                kind: dom::error::DOMExceptionKind::NotSupportedError,
                message: "open() on a Document without a browsing context is not supported.",
            });
        }
        // document.cc:3806-3811: an active parser whose script nesting
        // level is greater than 0.
        if d.GetScriptableDocumentParser()
            .is_some_and(|parser| parser.IsParsing() && parser.IsExecutingScript())
        {
            return HostResult::default();
        }
        // document.cc:3813-3820.
        if d.IgnoreOpensDuringUnload() || d.IgnoreOpensAndWritesForAbort() {
            return HostResult::default();
        }
        // Document::open() (document.cc:3960-3964): stopping a provisional
        // navigation (FrameLoader::StopAllLoaders) and the queued form
        // submission (document.cc:3969-3970) are the frame's and are not
        // reached from here yet; the pending javascript: URLs are the
        // Document's.
        d.CancelPendingJavaScriptUrls();
    }
    // The child frames' unload events (document.cc:3980-3993) are not
    // dispatched yet. RemoveAllEventListenersRecursively (document.cc:4003):
    // every shadow-including inclusive descendant and the Window.
    remove_all_event_listeners();
    // Document::ImplicitOpen (document.cc:4074-4100): RemoveChildren, as
    // ContainerNode::RemoveChildren, through the Document's mutation path
    // so frames, focus and layout detach with the removed nodes.
    emit(&DOMMutation {
        mutation_type: DOMMutationType::kInsertNodes,
        target_node_id: receiver,
        source_node_id: receiver,
        nodes: Vec::new(),
        insertion: dom::dom_mutation::DOMNodeInsertion::ReplaceChildren,
        ..Default::default()
    });
    // The rest of ImplicitOpen and SetWasCreatedByScript(true).
    if let Some(parser) = parser.borrow_mut().as_mut() {
        parser.ImplicitOpen();
    }
    // is_initial_empty_document_ = false and FrameLoader::DidExplicitOpen
    // (document.cc:4014-4017) belong to the frame and are not reached yet.
    HostResult::default()
}

/// Document::setTitle (document.cc) on the Document node `receiver`, the
/// converted DOMString `title`: under an `<svg>` document element the SVG
/// `<title>` (created and inserted as its first child when missing) takes
/// the text (SVGTitleElement::SetText); under an HTML document element the
/// HTML `<title>` (created and appended to head() when missing; nothing
/// without a head) takes it (HTMLTitleElement::setText). Each mutation runs
/// through the Document's mutation path before the next is built.
pub fn DocumentSetTitle(
    document: &std::cell::RefCell<dom::DOM>,
    receiver: u64,
    title: &HostValue,
    emit: &mut dyn FnMut(&DOMMutation),
) -> HostResult {
    const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";
    let (title_id, create) = {
        let owner = document.borrow();
        let d = owner.GetDocument();
        let Some(index) = d.FindNodeById(receiver) else {
            return HostResult::default();
        };
        let Some(root) = d.DocumentElementOf(index) else {
            return HostResult::default();
        };
        let root_node = d.Node(root);
        let svg_root = root_node.IsElement("svg", dom::persistent_document::DOMNamespace::kSVG);
        if !svg_root && root_node.Namespace() != dom::persistent_document::DOMNamespace::kHTML {
            return HostResult::default();
        }
        match d.TitleElementFor(index) {
            Some(title) => (d.Node(title).Id(), None),
            None => {
                // The parent and reference child of the new title element:
                // the svg root's first child, or head() (document.cc
                // Document::head: the first HTMLHeadElement child of the
                // document element).
                let (parent, before) = if svg_root {
                    (root_node.Id(), root_node.Children().first().map(|&child| d.Node(child).Id()))
                } else {
                    let Some(head) = root_node
                        .Children()
                        .iter()
                        .copied()
                        .find(|&child| d.Node(child).IsHTMLElement("head"))
                    else {
                        return HostResult::default();
                    };
                    (d.Node(head).Id(), None)
                };
                let created = if svg_root {
                    CreateNode(
                        d,
                        index,
                        receiver,
                        "createElementNS",
                        &[HostValue::String(SVG_NAMESPACE.into()), HostValue::String("title".into())],
                    )
                } else {
                    CreateNode(d, index, receiver, "createElement", &[HostValue::String("title".into())])
                };
                let DOMOperation::Mutate { mutation, .. } = created else {
                    return HostResult::default();
                };
                (mutation.child_node_id, Some((mutation, parent, before)))
            }
        }
    };
    if let Some((creation, parent, before)) = create {
        emit(&creation);
        emit(&DOMMutation {
            mutation_type: if before.is_some() {
                DOMMutationType::kInsertBefore
            } else {
                DOMMutationType::kAppendChild
            },
            target_node_id: parent,
            child_node_id: title_id,
            before_node_id: before.unwrap_or(0),
            ..Default::default()
        });
    }
    // HTMLTitleElement::setText / SVGTitleElement::SetText: the element's
    // children become one Text node with the value (Node::setTextContent).
    let (text, units) = match title {
        HostValue::String(text) => (text.clone(), None),
        HostValue::String16(units) => (String::from_utf16_lossy(units), Some(units.clone())),
        _ => (String::new(), None),
    };
    emit(&DOMMutation {
        mutation_type: DOMMutationType::kSetTextContent,
        target_node_id: title_id,
        value: text,
        utf16_value: units,
        ..Default::default()
    });
    HostResult::default()
}

/// Document.close() (document.idl; document.cc:4274-4314) on the frame's
/// Document `receiver`.
pub fn DocumentClose(
    document: &std::cell::RefCell<dom::DOM>,
    receiver: u64,
    parser: &DocumentParserSlot,
) -> HostResult {
    {
        let owner = document.borrow();
        let d = owner.GetDocument();
        // document.cc:4277-4281.
        if !IsHTMLDocument(d, receiver) {
            return InvalidState("Only HTML documents support close().");
        }
        // document.cc:4299-4304: no script-created parser, return.
        if !IsParserHostDocument(d, receiver)
            || !d.GetScriptableDocumentParser().is_some_and(|parser| {
                parser.WasCreatedByScript() && parser.IsParsing()
            })
        {
            return HostResult::default();
        }
    }
    // document.cc:4306-4308: the explicit EOF.
    if let Some(parser) = parser.borrow_mut().as_mut() {
        parser.Finish();
    }
    // document.cc:4310-4312.
    let owner = document.borrow();
    let d = owner.GetDocument();
    if d.GetDocumentParser().map_or(true, |parser| !parser.IsParsing()) {
        d.SetReadyState(dom::document_parser_lifecycle::DocumentReadyState::Complete);
    }
    // CheckCompleted (document.cc:4313: FrameLoader's load completion, the
    // readystatechange and load events) is not run for a script-created
    // parser yet.
    HostResult::default()
}
