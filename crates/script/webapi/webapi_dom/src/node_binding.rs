//! The native implementations of the generated core/dom node interfaces
//! (idl/node.idl, element.idl, character_data.idl, text.idl, comment.idl,
//! processing_instruction.idl, document_fragment.idl, document.idl and the
//! ParentNode / ChildNode / NonDocumentTypeChildNode / NonElementParentNode
//! mixins) over the live `dom::Document` (Blink core/dom node.cc,
//! container_node.cc, element.cc, character_data.cc, text.cc, document.cc).
//!
//! The binding reads the live document under the facade's read borrow. A
//! setter or method that changes the tree records the one `DOMMutation` it
//! needs; `bindings::Dispatch` returns it as a `DOMOperation` the facade
//! applies after releasing its borrow (`operations::Run`), through
//! `dom::document_mutation`.

use dom::dom_mutation::{DOMMutation, DOMMutationType, DOMNodeInsertion, DOMNodeOrString};
use dom::persistent_document::{DOMNamespace, DOMNodeType, DOMShadowRootMode};
use dom::Document;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::{DOMString, FromHostResult, IDLException, IDLResult, IntoIDLValue};

use crate::idl::*;
use crate::node::IsCharacterData;

/// The services a generated node member reaches outside this area: ports
/// the facade implements over the Page's doors and over value roots an
/// area may not name (crates/script/webapi/README.md, store traits).
pub trait NodeBindingHost {
    /// Document::hasFocus (core/dom/document.cc): the Page's
    /// FocusController state for this document's frame.
    fn DocumentHasFocus(&self, document: &Document) -> bool;
    /// Whether the document is attached to a visible Page.
    fn IsPageVisible(&self) -> bool;
    /// Path::length (platform/geometry/path.cc) of parsed SVG path data,
    /// over the platform path value service; `None` for invalid geometry.
    fn PathLength(&self, path: &dom::svg_path_parser::ParsedSVGPath) -> Option<f32>;
    /// ContainerNode::QuerySelectorAll (container_node.cc ->
    /// SelectorQuery::QueryAll, the CSS area's): the static NodeList of
    /// node `index` (wrapper `root`) for `selectors`, the converted
    /// DOMString.
    fn QuerySelectorAll(
        &self,
        document: &Document,
        index: usize,
        root: u64,
        selectors: HostValue,
    ) -> HostResult;
    /// ContainerNode::QuerySelector, Element::matches and Element::closest
    /// (SelectorQuery::QueryFirst / Match / Closest).
    fn QuerySelector(
        &self,
        document: &Document,
        index: usize,
        query: SelectorQueryOperation,
        selectors: HostValue,
    ) -> HostResult;
    /// ContainerNode::getElementsByTagName / getElementsByClassName and
    /// Document::getElementsByName: the root's live collection
    /// (NodeListsNodeData's cached HTMLCollection / NameNodeList, held by
    /// the facade's collection table).
    fn ElementsCollection(
        &self,
        root: u64,
        collection: ElementsCollectionKind,
        query: HostValue,
    ) -> HostResult;
    /// Node::childNodes, ParentNode::children and the Document's
    /// HTMLCollection attributes (node.cc ChildNodes, container_node.cc
    /// Children, document.cc images / embeds / links / forms / scripts /
    /// anchors): the root's one cached live collection ([SameObject];
    /// NodeListsNodeData's ChildNodeList / HTMLCollection, held by the
    /// facade's collection table). The default is the host without one.
    fn LiveCollection(&self, root: u64, collection: LiveCollectionKind) -> HostResult {
        let _ = (root, collection);
        webapi_bindings::host_result::type_error("Illegal invocation")
    }
    /// DocumentOrShadowRoot::activeElement (tree_scope.cc
    /// TreeScope::AdjustedFocusedElement over the frame's
    /// FocusController): the focused element's wrapper, `None` when no
    /// element is focused (the binding then answers the body).
    fn ActiveElement(&self, document: &Document) -> Option<u64> {
        let _ = document;
        None
    }
    /// Document::currentScriptForBinding (document.cc): the script element
    /// the Window's script runner is executing, `None` outside one.
    fn CurrentScript(&self) -> Option<u64> {
        None
    }
    /// Element::classList (element.cc: the element's [SameObject]
    /// DOMTokenList over `class`, in its rare data; the wrapper lives in the
    /// Window's store).
    fn ClassList(&self, element: u64) -> HostResult {
        let _ = element;
        webapi_bindings::host_result::type_error("Illegal invocation")
    }
    /// Element::part (element.cc:12845-12853: the element's [SameObject]
    /// DOMTokenList over `part`, in its rare data; the wrapper lives in the
    /// Window's store).
    fn Part(&self, element: u64) -> HostResult {
        let _ = element;
        webapi_bindings::host_result::type_error("Illegal invocation")
    }
    /// Document::implementation (document.cc: the [SameObject]
    /// DOMImplementation, a wrapper of the Window's store).
    fn Implementation(&self, document: u64) -> HostResult {
        let _ = document;
        webapi_bindings::host_result::type_error("Illegal invocation")
    }
    /// DocumentOrShadowRoot::getSelection (tree_scope.cc
    /// TreeScope::GetSelection): the document's DOMSelection wrapper.
    fn Selection(&self) -> HostResult {
        webapi_bindings::host_result::type_error("Illegal invocation")
    }
    /// Path::PointAtLength (platform/geometry/path.cc) of parsed SVG path
    /// data, over the platform path value service; `None` for invalid
    /// geometry. The default is the host without that service.
    fn PathPointAtLength(
        &self,
        path: &dom::svg_path_parser::ParsedSVGPath,
        length: f32,
    ) -> Option<(f32, f32)> {
        let _ = (path, length);
        None
    }
    /// An SVG element's animated property (svg_element.h: the element owns
    /// its SVGAnimatedPropertyBase objects, so each is the same object on
    /// every read): element `element`'s property `kind` over `attribute`,
    /// a wrapper of the Window's store (`svg_types`).
    fn SVGAnimatedProperty(
        &self,
        element: u64,
        attribute: &'static str,
        kind: crate::svg_types::SVGAnimatedPropertyKind,
    ) -> HostResult {
        let _ = (element, attribute, kind);
        webapi_bindings::host_result::type_error("Illegal invocation")
    }
    /// SVGPointTearOff::CreateDetached (svg_point_tear_off.cc): a new
    /// SVGPoint wrapper of the Window's store.
    fn CreateSVGPoint(&self, x: f32, y: f32) -> HostResult {
        let _ = (x, y);
        webapi_bindings::host_result::type_error("Illegal invocation")
    }
    /// SVGSVGElement::createSVGRect (svg_svg_element.cc:462-464).
    fn CreateSVGRect(&self) -> HostResult {
        webapi_bindings::host_result::type_error("Illegal invocation")
    }
    /// Element's Attr node members (element.cc getAttributeNode /
    /// setAttributeNode / removeAttributeNode): the element's Attr nodes
    /// live in the Window's store (`named_node_map::AttrNodes`, held by the
    /// facade); answers the Attr wrapper and the attribute mutation.
    fn AttrNode(
        &self,
        document: &Document,
        element: u64,
        operation: crate::named_node_map::ElementAttrOperation,
    ) -> IDLResult<(Option<HostObjectRef>, Option<DOMMutation>)> {
        let _ = (document, element, operation);
        Err(IDLException::TypeError("Illegal invocation".into()))
    }
}

/// The live collection a Node / ParentNode / Document attribute returns
/// (collection_type.h CollectionType: kNodeChildren, kDocImages,
/// kDocEmbeds, kDocLinks, kDocForms, kDocScripts, kDocAnchors and the
/// ChildNodeList).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveCollectionKind {
    ChildNodes,
    Children,
    Images,
    Embeds,
    Links,
    Forms,
    Scripts,
    Anchors,
    All,
}

/// A node member whose work runs with the document borrow released and
/// the facade's mutable host: it creates a live object in the Window's
/// store, runs the parser, creates an Event or reads the Page's geometry.
/// `bindings::Dispatch` returns it as `NodeOperation::Deferred`.
pub enum NodeRequest {
    /// Document::createEvent (document.cc -> EventFactory, the events
    /// area's): the event interface's uninitialized Event.
    CreateEvent { event_type: String },
    /// Element::getClientRects / getBoundingClientRect (element.cc): the
    /// Page's geometry door after the lifecycle update, as the geometry
    /// area's DOMRectList / DOMRect wrapper.
    ClientRects { bounding: bool },
    /// Document::createRange (document.cc): a new live Range at the
    /// document's start.
    CreateRange,
    /// Document::createTreeWalker / createNodeIterator (document.cc ->
    /// TreeWalker::Create / NodeIterator::Create).
    CreateTraversal {
        tree_walker: bool,
        root: HostObjectRef,
        what_to_show: u32,
        filter: Option<javascript::javascript_runtime::JavaScriptFunction>,
    },
    /// Document::write / writeln (document.cc Document::write(isolate,
    /// text) -> Document::write(String)): the texts, in
    /// order, for the parser's insertion point.
    Write { text: Vec<HostValue>, newline: bool },
    /// Document::open(isolate, type, replace) (document.cc:4247-4256): the
    /// document open steps, returning the Document.
    Open,
    /// Document::close (document.cc:4274-4314).
    Close,
    /// Document::setTitle (document.cc): the converted DOMString, set on
    /// the Document's title element after creating it when missing
    /// (`document::DocumentSetTitle`).
    SetTitle { title: HostValue },
}

/// The selector query a ParentNode / Element member runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectorQueryOperation {
    QuerySelector,
    Matches,
    Closest,
}

/// The live element collection a ContainerNode / Document member returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementsCollectionKind {
    TagName,
    /// TagCollectionNS (tag_collection.cc:43-63).
    TagNameNS,
    ClassName,
    Name,
}

/// The host of a binding the facade's services do not reach (a generated
/// constructor): no focus, no path geometry, no selector queries.
pub struct NoNodeBindingHost;

impl NodeBindingHost for NoNodeBindingHost {
    fn IsPageVisible(&self) -> bool {
        false
    }
    fn DocumentHasFocus(&self, _: &Document) -> bool {
        false
    }
    fn PathLength(&self, _: &dom::svg_path_parser::ParsedSVGPath) -> Option<f32> {
        None
    }
    fn QuerySelectorAll(
        &self,
        _: &Document,
        _: usize,
        _: u64,
        _: HostValue,
    ) -> HostResult {
        webapi_bindings::host_result::type_error("Illegal invocation")
    }
    fn QuerySelector(
        &self,
        _: &Document,
        _: usize,
        _: SelectorQueryOperation,
        _: HostValue,
    ) -> HostResult {
        webapi_bindings::host_result::type_error("Illegal invocation")
    }
    fn ElementsCollection(
        &self,
        _: u64,
        _: ElementsCollectionKind,
        _: HostValue,
    ) -> HostResult {
        webapi_bindings::host_result::type_error("Illegal invocation")
    }
}

/// A node receiver of the generated interfaces.
pub struct NodeBinding<'a> {
    pub(crate) document: &'a Document,
    pub(crate) index: usize,
    pub(crate) receiver: u64,
    pub(crate) host: &'a dyn NodeBindingHost,
    /// Element::setPointerCapture / releasePointerCapture /
    /// hasPointerCapture's request, which the facade runs through the
    /// Page's pointer capture door once the document borrow is released.
    pub(crate) pointer_capture: Option<(crate::doors::PointerCaptureOperation, i32)>,
    /// A Document member's request the facade runs once the document
    /// borrow is released (`NodeRequest`).
    pub(crate) node_request: Option<NodeRequest>,
    /// The mutation a setter or method asked for.
    pub(crate) mutation: Option<DOMMutation>,
    /// The mutation's DOM-engine exception becomes a thrown exception
    /// (tree insertions, whose remaining checks run in the DOM engine).
    pub(crate) catch_dom_exception: bool,
}

const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS_NAMESPACE: &str = "http://www.w3.org/2000/xmlns/";

fn Object(document: &Document, node: usize) -> HostObjectRef {
    HostObjectRef {
        id: document.Node(node).Id(),
    }
}

fn Text(text: impl Into<String>) -> DOMString {
    DOMString::Text(text.into())
}

fn NotFound(message: &str) -> IDLException {
    IDLException::DOM("NotFoundError", message)
}

fn HierarchyRequest(message: &str) -> IDLException {
    IDLException::DOM("HierarchyRequestError", message)
}

/// Document::importNode's (boolean or ImportNodeOptions) argument
/// (document.cc): whether the clone is deep. Also read by the facade's
/// import of another Document's node.
pub fn ImportNodeDeep(options: &HostValue) -> IDLResult<bool> {
    Ok(match options {
        HostValue::Record(fields) => {
            if fields.iter().any(|(key, _)| key == "customElementRegistry") {
                return Err(IDLException::DOM(
                    "NotSupportedError",
                    "Explicit custom element registries are not supported.",
                ));
            }
            !fields
                .iter()
                .any(|(key, value)| key == "selfOnly" && matches!(value, HostValue::Boolean(true)))
        }
        HostValue::Boolean(deep) => *deep,
        _ => false,
    })
}

/// node.cc Node::compareDocumentPosition's flags.
pub const DOCUMENT_POSITION_DISCONNECTED: u16 = 0x01;
pub const DOCUMENT_POSITION_PRECEDING: u16 = 0x02;
pub const DOCUMENT_POSITION_FOLLOWING: u16 = 0x04;
pub const DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC: u16 = 0x20;

impl<'a> NodeBinding<'a> {
    pub fn new(
        document: &'a Document,
        index: usize,
        receiver: u64,
        host: &'a dyn NodeBindingHost,
    ) -> Self {
        Self {
            document,
            index,
            receiver,
            host,
            pointer_capture: None,
            node_request: None,
            mutation: None,
            catch_dom_exception: false,
        }
    }

    fn Node(&self) -> &dom::persistent_document::DOMNode {
        self.document.Node(self.index)
    }

    fn Reference(&self, node: Option<usize>) -> Option<HostObjectRef> {
        node.map(|node| Object(self.document, node))
    }

    // cpp: Node::assignedSlotForBinding (core/dom/node.cc:3581-3589).
    // Both Element and Text expose the assignment only for an open root.
    fn ExposedAssignedSlot(&self) -> Option<HostObjectRef> {
        let root = self.document.ShadowRoot(self.Node().Parent()?)?;
        if self.document.ShadowRootMode(root) != Some(DOMShadowRootMode::kOpen) {
            return None;
        }
        self.Reference(self.document.AssignedSlot(self.index))
    }

    /// The node a host reference names (an argument already brand-checked
    /// by the generated wrapper).
    fn Resolve(&self, node: HostObjectRef) -> IDLResult<usize> {
        self.document
            .FindNodeById(node.id)
            .ok_or_else(|| IDLException::TypeError("The node no longer exists.".into()))
    }

    fn Mutate(&mut self, mutation: DOMMutation) {
        self.mutation = Some(mutation);
    }

    fn ElementChildren(&self) -> impl Iterator<Item = usize> + '_ {
        self.Node()
            .Children()
            .iter()
            .copied()
            .filter(|&child| self.document.Node(child).Type() == DOMNodeType::kElement)
    }

    fn FirstElementChild(&self) -> Option<HostObjectRef> {
        self.Reference(self.ElementChildren().next())
    }

    fn LastElementChild(&self) -> Option<HostObjectRef> {
        self.Reference(self.ElementChildren().last())
    }

    fn ChildElementCount(&self) -> u32 {
        self.ElementChildren().count() as u32
    }

    /// ChildNode::remove (node.cc Node::remove): the parent's RemoveChild.
    fn RemoveFromParent(&mut self) {
        if let Some(parent) = self.Node().Parent() {
            self.Mutate(DOMMutation {
                mutation_type: DOMMutationType::kRemoveChild,
                target_node_id: self.document.Node(parent).Id(),
                child_node_id: self.receiver,
                ..Default::default()
            });
        }
    }

    // NonElementParentNode::getElementById (TreeScope::getElementById).
    fn GetElementById(&self, id: DOMString) -> Option<HostObjectRef> {
        self.Reference(
            self.document
                .FindElementByIdInTreeScope(self.index, &id.ToText()),
        )
    }

    /// The node's parent across a shadow root boundary (its host).
    fn ShadowIncludingParent(&self, node: usize) -> Option<usize> {
        self.document
            .Node(node)
            .Parent()
            .or_else(|| self.document.ShadowHost(node))
    }

    /// ContainerNode::EnsurePreInsertionValidity (container_node.cc) for
    /// inserting `node` before `child` into this node.
    fn EnsurePreInsertionValidity(&self, node: usize, child: Option<usize>) -> IDLResult<()> {
        self.EnsurePreInsertionValidityOf(self.index, node, child)
    }

    /// EnsurePreInsertionValidity with `parent` as the container.
    fn EnsurePreInsertionValidityOf(
        &self,
        parent: usize,
        node: usize,
        child: Option<usize>,
    ) -> IDLResult<()> {
        if !matches!(
            self.document.Node(parent).Type(),
            DOMNodeType::kElement | DOMNodeType::kDocument | DOMNodeType::kDocumentFragment
        ) {
            return Err(HierarchyRequest(
                "This node type does not support this method.",
            ));
        }
        let mut ancestor = Some(parent);
        while let Some(current) = ancestor {
            if current == node {
                return Err(HierarchyRequest("The new child element contains the parent."));
            }
            ancestor = self.ShadowIncludingParent(current);
        }
        if self.document.Node(node).Type() == DOMNodeType::kDocument {
            return Err(HierarchyRequest("Nodes of type '#document' may not be inserted inside nodes of type this node."));
        }
        if let Some(child) = child {
            if self.document.Node(child).Parent() != Some(parent) {
                return Err(NotFound(
                    "The node before which the new node is to be inserted is not a child of this node.",
                ));
            }
        }
        Ok(())
    }

    fn CharacterDataUnits(&self) -> Vec<u16> {
        let units = self.document.CharacterDataUTF16Slice(self.index);
        if units.is_empty() {
            self.Node().Data().encode_utf16().collect()
        } else {
            units.to_vec()
        }
    }

    /// CharacterData::replaceData (character_data.cc:146-180): offset and
    /// count in UTF-16 code units through the DOM's partial replace.
    fn ReplaceCharacterData(&mut self, offset: u32, count: u32, data: &DOMString) -> IDLResult<()> {
        let length = self.CharacterDataUnits().len();
        let offset = offset as usize;
        if offset > length {
            return Err(IDLException::DOM(
                "IndexSizeError",
                format!("The offset {offset} is greater than the node's length ({length})."),
            ));
        }
        let count = (count as usize).min(length - offset);
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kReplaceCharacterData,
            target_node_id: self.receiver,
            offset,
            count,
            value: data.ToText(),
            utf16_value: Some(data.ToUnits().into()),
            ..Default::default()
        });
        Ok(())
    }

    /// The element's attribute named by (namespace, local name).
    fn AttributeNS(&self, namespace: &str, local_name: &str) -> Option<usize> {
        self.Node()
            .Attributes()
            .iter()
            .position(|attribute| {
                attribute.local_name == local_name && attribute.namespace_uri == namespace
            })
    }

    /// Element::getAttribute's qualified-name match (element.cc
    /// LookupAttributeQualifiedName): an HTML element in an HTML document
    /// matches the ASCII-lowercased name.
    fn QualifiedAttribute(&self, name: &str) -> Option<usize> {
        let node = self.Node();
        let name = if node.Namespace() == DOMNamespace::kHTML {
            name.to_ascii_lowercase()
        } else {
            name.to_owned()
        };
        node.Attributes().iter().position(|attribute| {
            if attribute.prefix.is_empty() {
                attribute.local_name == name
            } else {
                format!("{}:{}", attribute.prefix, attribute.local_name) == name
            }
        })
    }

    /// The legacy attribute operations (`element::AttributeOperation`),
    /// recording their mutation.
    fn AttributeOperation(&mut self, member: &str, arguments: &[HostValue]) -> IDLResult<HostValue> {
        match crate::element::AttributeOperation(
            self.document,
            self.index,
            self.receiver,
            member,
            arguments,
        ) {
            crate::operations::DOMOperation::Done(result) => FromHostResult(result),
            crate::operations::DOMOperation::Mutate {
                mutation, result, ..
            } => {
                self.Mutate(mutation);
                FromHostResult(result)
            }
        }
    }

    /// The legacy Node / Element setters (`operations::SetNodeAttribute`).
    fn SetNodeAttribute(&mut self, member: &str, value: HostValue) -> IDLResult<()> {
        match crate::operations::SetNodeAttribute(
            self.document,
            self.index,
            self.receiver,
            member,
            &[value],
        ) {
            Some(crate::operations::DOMOperation::Mutate { mutation, .. }) => {
                self.Mutate(mutation);
                Ok(())
            }
            Some(crate::operations::DOMOperation::Done(result)) => FromHostResult(result).map(drop),
            None => Err(IDLException::NotImplemented),
        }
    }

    fn StringValue(value: DOMString) -> HostValue {
        match value {
            DOMString::Text(text) => HostValue::String(text),
            DOMString::Units(units) => HostValue::String16(units),
        }
    }

    /// Document::CreateElementForBinding / createElementNS with the
    /// ElementCreationOptions `is` (or the legacy string form).
    fn CreateElement(
        &mut self,
        namespace: Option<Option<DOMString>>,
        name: DOMString,
        options: Option<HostValue>,
    ) -> IDLResult<HostObjectRef> {
        // document.cc:734-740,1415-1424,1499-1517,1563-1608. Validate
        // before allocating a node. The NS overload first validates the
        // prefix and local name, then checks the entire name with options.
        let name_text = match name {
            DOMString::Text(text) => text,
            DOMString::Units(units) => String::from_utf16_lossy(&units),
        };
        if let Some(uri) = &namespace {
            let uri = uri.as_ref().map(DOMString::ToText);
            crate::dom_parsing::CreateQualifiedName(uri.as_deref().unwrap_or_default(), &name_text)?;
        }
        if (namespace.is_none() || options.is_some())
            && !crate::dom_parsing::IsValidElementLocalName(&name_text)
        {
            return Err(IDLException::DOM(
                "InvalidCharacterError",
                format!("The tag name provided ('{name_text}') is not a valid name."),
            ));
        }
        let is = match options {
            Some(HostValue::Record(fields)) => fields.into_iter().find_map(|(key, value)| {
                (key == "is").then_some(value)
            }),
            Some(value @ (HostValue::String(_) | HostValue::String16(_))) => Some(value),
            _ => None,
        };
        let mut arguments = Vec::new();
        let member = match namespace {
            Some(namespace) => {
                arguments.push(namespace.map_or(HostValue::Null(Default::default()), Self::StringValue));
                "createElementNS"
            }
            None => "createElement",
        };
        arguments.push(HostValue::String(name_text));
        if let Some(is) = is {
            arguments.push(is);
        }
        self.CreateNode(member, &arguments)
    }

    fn CreateNode(&mut self, member: &str, arguments: &[HostValue]) -> IDLResult<HostObjectRef> {
        match crate::document::CreateNode(self.document, self.index, self.receiver, member, arguments) {
            crate::operations::DOMOperation::Mutate { mutation, result, .. } => {
                self.Mutate(mutation);
                HostObjectRef::FromValue(FromHostResult(result)?)
            }
            crate::operations::DOMOperation::Done(result) => {
                HostObjectRef::FromValue(FromHostResult(result)?)
            }
        }
    }

    // node.cc Node::getRootNode.
    fn RootNode(&self, composed: bool) -> usize {
        let mut node = self.index;
        loop {
            if let Some(parent) = self.document.Node(node).Parent() {
                node = parent;
            } else if composed {
                match self.document.ShadowHost(node) {
                    Some(host) => node = host,
                    None => return node,
                }
            } else {
                return node;
            }
        }
    }

    /// The window's document (Blink's [CallWith=Document] of a constructor).
    fn WindowDocument(&self) -> usize {
        self.document.Root()
    }

    fn Allocate(&mut self, mutation_type: DOMMutationType, data: Option<&DOMString>) -> HostObjectRef {
        let id = self.document.NextNodeId();
        self.Mutate(DOMMutation {
            mutation_type,
            target_node_id: self.document.Node(self.WindowDocument()).Id(),
            child_node_id: id,
            value: data.map(|data| data.ToText()).unwrap_or_default(),
            utf16_value: data.and_then(|data| data.Units()),
            ..Default::default()
        });
        HostObjectRef { id }
    }

    /// The ParentNode prepend / append / replaceChildren and ChildNode
    /// before / after / replaceWith methods (node.cc): the converted
    /// (Node or DOMString or TrustedScript) arguments become one
    /// `kInsertNodes` mutation the DOM engine runs (ConvertNodeUnionsIntoNode
    /// and the insertion). A ChildNode without a parent does nothing.
    fn InsertNodes(&mut self, insertion: DOMNodeInsertion, nodes: Vec<HostValue>) -> IDLResult<()> {
        let child_node = matches!(
            insertion,
            DOMNodeInsertion::Before | DOMNodeInsertion::After | DOMNodeInsertion::ReplaceWith
        );
        let parent = if child_node {
            match self.Node().Parent() {
                Some(parent) => parent,
                None => return Ok(()),
            }
        } else {
            self.index
        };
        let mut items = Vec::with_capacity(nodes.len());
        for value in nodes {
            items.push(match value {
                HostValue::Object(node) => {
                    let index = self.Resolve(node)?;
                    self.EnsurePreInsertionValidityOf(parent, index, None)?;
                    DOMNodeOrString::Node(node.id)
                }
                HostValue::String(text) => {
                    DOMNodeOrString::String(text.encode_utf16().collect::<Vec<_>>().into())
                }
                HostValue::String16(units) => DOMNodeOrString::String(units),
                _ => return Err(IDLException::TypeError("A Node or string was expected.".into())),
            });
        }
        if !matches!(
            self.document.Node(parent).Type(),
            DOMNodeType::kElement | DOMNodeType::kDocument | DOMNodeType::kDocumentFragment
        ) {
            return Err(HierarchyRequest("This node type does not support this method."));
        }
        let document = if self.Node().Type() == DOMNodeType::kDocument {
            self.receiver
        } else {
            self.Node()
                .OwnerDocumentNode()
                .map_or_else(|| self.document.Node(self.WindowDocument()).Id(), |owner| owner.Id())
        };
        self.catch_dom_exception = true;
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kInsertNodes,
            target_node_id: self.document.Node(parent).Id(),
            child_node_id: if child_node { self.receiver } else { 0 },
            source_node_id: document,
            nodes: items,
            insertion,
            ..Default::default()
        });
        Ok(())
    }

    /// Whether Node::normalize changes the subtree: an empty Text node, or a
    /// Text node followed by a Text sibling.
    fn NeedsNormalize(&self, node: usize) -> bool {
        let children = self.document.Node(node).Children();
        children.iter().enumerate().any(|(position, &child)| {
            let child_node = self.document.Node(child);
            if child_node.Type() == DOMNodeType::kText {
                child_node.Data().is_empty()
                    || children.get(position + 1).is_some_and(|&next| {
                        self.document.Node(next).Type() == DOMNodeType::kText
                    })
            } else {
                self.NeedsNormalize(child)
            }
        })
    }
}

/// HostObjectRef out of a converted host value.
trait FromValue: Sized {
    fn FromValue(value: HostValue) -> IDLResult<Self>;
}

impl FromValue for HostObjectRef {
    fn FromValue(value: HostValue) -> IDLResult<Self> {
        match value {
            HostValue::Object(object) => Ok(object),
            _ => Err(IDLException::TypeError("A node was expected.".into())),
        }
    }
}

// ---------------------------------------------------------------- Node

impl NodeImpl for NodeBinding<'_> {
    // Node::childNodes (node.cc): the node's cached ChildNodeList.
    fn childNodes(&self) -> IDLResult<HostObjectRef> {
        self.LiveCollection(LiveCollectionKind::ChildNodes)
    }
    // node.h getNodeType().
    fn getNodeType(&self) -> IDLResult<u16> {
        let node = self.Node();
        Ok(if node.IsCDATASection() {
            4
        } else {
            crate::node::NodeTypeNumber(node.Type()) as u16
        })
    }

    fn nodeName(&self) -> IDLResult<DOMString> {
        Ok(Text(crate::node::NodeName(self.document, self.index)))
    }

    // node.cc Node::baseURI: GetDocument().BaseURL().GetString(), the
    // Document's frozen base URL (Document::UpdateBaseURL).
    fn baseURI(&self) -> IDLResult<DOMString> {
        Ok(Text(self.document.BaseURL().AsStr()))
    }

    // node.cc Node::isConnected: the shadow-including root is a Document.
    fn isConnected(&self) -> IDLResult<bool> {
        Ok(self.document.Node(self.RootNode(true)).Type() == DOMNodeType::kDocument)
    }

    fn ownerDocument(&self) -> IDLResult<Option<HostObjectRef>> {
        let node = self.Node();
        if node.Type() == DOMNodeType::kDocument {
            return Ok(None);
        }
        Ok(node.OwnerDocumentNode().map(|owner| HostObjectRef { id: owner.Id() }))
    }

    fn parentNode(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Reference(self.Node().Parent()))
    }

    fn parentElement(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Reference(
            self.Node()
                .Parent()
                .filter(|&parent| self.document.Node(parent).Type() == DOMNodeType::kElement),
        ))
    }

    fn hasChildren(&mut self) -> IDLResult<bool> {
        Ok(!self.Node().Children().is_empty())
    }

    fn firstChild(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Reference(self.Node().Children().first().copied()))
    }

    fn lastChild(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Reference(self.Node().Children().last().copied()))
    }

    // core/dom/node.h:231-234 and element.h:2808-2816. The persistent
    // tree already stores null at both ends of the sibling chain.
    fn previousSibling(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Reference(self.Node().PreviousSibling()))
    }

    fn nextSibling(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Reference(self.Node().NextSibling()))
    }

    fn getRootNode(&mut self, options: GetRootNodeOptions) -> IDLResult<HostObjectRef> {
        Ok(Object(self.document, self.RootNode(options.composed)))
    }

    fn nodeValue(&self) -> IDLResult<Option<DOMString>> {
        Ok(IsCharacterData(self.Node().Type()).then(|| DOMString::FromUnits(&self.CharacterDataUnits())))
    }

    // node.cc Node::setNodeValue: only CharacterData has a value.
    fn setNodeValue(&mut self, value: Option<DOMString>) -> IDLResult<()> {
        if !IsCharacterData(self.Node().Type()) {
            return Ok(());
        }
        let value = value.unwrap_or_default();
        self.SetNodeAttribute("nodeValue", Self::StringValue(value))
    }

    fn textContentForBinding(&self) -> IDLResult<HostValue> {
        let node = self.Node();
        if matches!(node.Type(), DOMNodeType::kDocument | DOMNodeType::kDocumentType) {
            return Ok(HostValue::Null(Default::default()));
        }
        Ok(HostValue::String(crate::node::TextContent(self.document, self.index)))
    }

    // node.cc Node::setTextContentForBinding: null is the empty string.
    fn setTextContentForBinding(&mut self, value: HostValue) -> IDLResult<()> {
        let value = match value {
            HostValue::Null(_) | HostValue::Undefined(_) => HostValue::String(String::new()),
            value => value,
        };
        self.SetNodeAttribute("textContent", value)
    }

    fn cloneNode(&mut self, deep: bool) -> IDLResult<HostObjectRef> {
        if self.Node().Type() == DOMNodeType::kDocument {
            return Err(IDLException::DOM(
                "NotSupportedError",
                "Cloning a Document is not supported.",
            ));
        }
        let id = self.document.NextNodeId();
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kCloneNode,
            target_node_id: self.receiver,
            child_node_id: id,
            bool_value: deep,
            ..Default::default()
        });
        Ok(HostObjectRef { id })
    }

    fn isEqualNode(&mut self, other: Option<HostObjectRef>) -> IDLResult<bool> {
        let other = other.and_then(|other| self.document.FindNodeById(other.id));
        Ok(other.is_some_and(|other| self.document.IsEqualNode(self.index, self.document, other)))
    }

    fn isSameNode(&mut self, other: Option<HostObjectRef>) -> IDLResult<bool> {
        Ok(other.is_some_and(|other| other.id == self.receiver))
    }

    // node.cc Node::compareDocumentPosition (no Attr nodes are bound).
    fn compareDocumentPosition(&mut self, other: HostObjectRef) -> IDLResult<u16> {
        const DISCONNECTED: u16 = 0x01;
        const PRECEDING: u16 = 0x02;
        const FOLLOWING: u16 = 0x04;
        const CONTAINS: u16 = 0x08;
        const CONTAINED_BY: u16 = 0x10;
        const IMPLEMENTATION_SPECIFIC: u16 = 0x20;
        let other = self.Resolve(other)?;
        if other == self.index {
            return Ok(0);
        }
        let path = |mut node: usize| {
            let mut path = vec![node];
            while let Some(parent) = self.document.Node(node).Parent() {
                path.push(parent);
                node = parent;
            }
            path.reverse();
            path
        };
        let this_path = path(self.index);
        let other_path = path(other);
        if this_path[0] != other_path[0] {
            // Disconnected trees: a consistent, implementation-specific order.
            let order = if other < self.index { PRECEDING } else { FOLLOWING };
            return Ok(DISCONNECTED | IMPLEMENTATION_SPECIFIC | order);
        }
        let common = this_path
            .iter()
            .zip(&other_path)
            .take_while(|(a, b)| a == b)
            .count();
        if common == other_path.len() {
            return Ok(CONTAINS | PRECEDING);
        }
        if common == this_path.len() {
            return Ok(CONTAINED_BY | FOLLOWING);
        }
        // core/dom/node.cc:2577-2594. At the first differing children,
        // test for the last sibling, then walk back from the second
        // child. Only ordinary DOM children are in these two paths.
        let first = this_path[common];
        let second = other_path[common];
        if self.document.Node(second).NextSibling().is_none() {
            return Ok(FOLLOWING);
        }
        if self.document.Node(first).NextSibling().is_none() {
            return Ok(PRECEDING);
        }
        let mut child = self.document.Node(second).PreviousSibling();
        while let Some(current) = child {
            if current == first {
                return Ok(FOLLOWING);
            }
            child = self.document.Node(current).PreviousSibling();
        }
        Ok(PRECEDING)
    }

    fn contains(&mut self, other: Option<HostObjectRef>) -> IDLResult<bool> {
        let Some(mut node) = other.and_then(|other| self.document.FindNodeById(other.id)) else {
            return Ok(false);
        };
        loop {
            if node == self.index {
                return Ok(true);
            }
            let Some(parent) = self.document.Node(node).Parent() else {
                return Ok(false);
            };
            node = parent;
        }
    }

    // container_node.cc ContainerNode::InsertBefore.
    fn insertBefore(&mut self, node: HostObjectRef, child: Option<HostObjectRef>) -> IDLResult<HostObjectRef> {
        let new_node = self.Resolve(node)?;
        let reference = child.map(|child| self.Resolve(child)).transpose()?;
        self.EnsurePreInsertionValidity(new_node, reference)?;
        self.catch_dom_exception = true;
        self.Mutate(DOMMutation {
            mutation_type: if reference.is_some() {
                DOMMutationType::kInsertBefore
            } else {
                DOMMutationType::kAppendChild
            },
            target_node_id: self.receiver,
            child_node_id: node.id,
            before_node_id: child.map_or(0, |child| child.id),
            ..Default::default()
        });
        Ok(node)
    }

    // container_node.cc ContainerNode::AppendChild.
    fn appendChild(&mut self, node: HostObjectRef) -> IDLResult<HostObjectRef> {
        let new_node = self.Resolve(node)?;
        self.EnsurePreInsertionValidity(new_node, None)?;
        self.catch_dom_exception = true;
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kAppendChild,
            target_node_id: self.receiver,
            child_node_id: node.id,
            ..Default::default()
        });
        Ok(node)
    }

    // container_node.cc ContainerNode::ReplaceChild: returns the old child.
    fn replaceChild(&mut self, node: HostObjectRef, child: HostObjectRef) -> IDLResult<HostObjectRef> {
        let new_node = self.Resolve(node)?;
        let old = self.Resolve(child)?;
        self.EnsurePreInsertionValidity(new_node, None)?;
        if self.document.Node(old).Parent() != Some(self.index) {
            return Err(NotFound("The node to be replaced is not a child of this node."));
        }
        self.catch_dom_exception = true;
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kReplaceChild,
            target_node_id: self.receiver,
            child_node_id: node.id,
            before_node_id: child.id,
            ..Default::default()
        });
        Ok(child)
    }

    // container_node.cc ContainerNode::RemoveChild.
    fn removeChild(&mut self, child: HostObjectRef) -> IDLResult<HostObjectRef> {
        let old = self.Resolve(child)?;
        if self.document.Node(old).Parent() != Some(self.index) {
            return Err(NotFound("The node to be removed is not a child of this node."));
        }
        self.catch_dom_exception = true;
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kRemoveChild,
            target_node_id: self.receiver,
            child_node_id: child.id,
            ..Default::default()
        });
        Ok(child)
    }

    // node.cc Node::normalize (the DOM engine's kNormalize).
    fn normalize(&mut self) -> IDLResult<()> {
        if self.NeedsNormalize(self.index) {
            self.Mutate(DOMMutation {
                mutation_type: DOMMutationType::kNormalize,
                target_node_id: self.receiver,
                ..Default::default()
            });
        }
        Ok(())
    }
}

/// The ParentNode insertion methods of an interface that includes the
/// mixin (node.cc Node::prepend / append / replaceChildren).
macro_rules! parent_node_insertion {
    () => {
        fn prepend(&mut self, nodes: Vec<HostValue>) -> IDLResult<()> {
            self.InsertNodes(DOMNodeInsertion::Prepend, nodes)
        }
        fn append(&mut self, nodes: Vec<HostValue>) -> IDLResult<()> {
            self.InsertNodes(DOMNodeInsertion::Append, nodes)
        }
        fn replaceChildren(&mut self, nodes: Vec<HostValue>) -> IDLResult<()> {
            self.InsertNodes(DOMNodeInsertion::ReplaceChildren, nodes)
        }
    };
}

/// The ParentNode selector queries (container_node.cc
/// ContainerNode::QuerySelector / QuerySelectorAll over SelectorQuery),
/// answered by the facade's port.
macro_rules! parent_node_queries {
    () => {
        fn querySelector(&mut self, selectors: DOMString) -> IDLResult<Option<HostObjectRef>> {
            let result = self.host.QuerySelector(
                self.document,
                self.index,
                SelectorQueryOperation::QuerySelector,
                IntoIDLValue::IntoIDLValue(selectors),
            );
            OptionalObject(result)
        }
        fn querySelectorAll(&mut self, selectors: DOMString) -> IDLResult<HostObjectRef> {
            let result = self.host.QuerySelectorAll(
                self.document,
                self.index,
                self.receiver,
                IntoIDLValue::IntoIDLValue(selectors),
            );
            HostObjectRef::FromValue(FromHostResult(result)?)
        }
    };
}

/// ContainerNode::getElementsByTagName / getElementsByClassName
/// (container_node.cc): the root's live HTMLCollection.
macro_rules! elements_collections {
    () => {
        fn getElementsByTagName(&mut self, qualifiedName: DOMString) -> IDLResult<HostObjectRef> {
            self.Collection(ElementsCollectionKind::TagName, qualifiedName)
        }
        fn getElementsByClassName(&mut self, classNames: DOMString) -> IDLResult<HostObjectRef> {
            self.Collection(ElementsCollectionKind::ClassName, classNames)
        }
        // ContainerNode::getElementsByTagNameNS (container_node.cc:1788-1793):
        // the cached TagCollectionNS; an empty namespace is the null
        // namespace. The query is "<namespace>\0<local name>"
        // (`collections::TagNameNSQuery`).
        fn getElementsByTagNameNS(
            &mut self,
            namespaceURI: Option<DOMString>,
            localName: DOMString,
        ) -> IDLResult<HostObjectRef> {
            let namespace = namespaceURI.map(|namespace| namespace.ToText()).unwrap_or_default();
            let query = crate::collections::TagNameNSQuery(&namespace, &localName.ToText());
            self.Collection(ElementsCollectionKind::TagNameNS, Text(query))
        }
    };
}

/// ParentNode::children (container_node.cc ContainerNode::Children): the
/// root's cached HTMLCollection of element children.
macro_rules! parent_node_children {
    () => {
        fn children(&self) -> IDLResult<HostObjectRef> {
            self.LiveCollection(LiveCollectionKind::Children)
        }
    };
}

impl NodeBinding<'_> {
    /// An Attr node member through the port; its mutation is the
    /// binding's.
    fn AttrNode(
        &mut self,
        operation: crate::named_node_map::ElementAttrOperation,
    ) -> IDLResult<Option<HostObjectRef>> {
        let (answer, mutation) = self.host.AttrNode(self.document, self.receiver, operation)?;
        if let Some(mutation) = mutation {
            self.Mutate(mutation);
        }
        Ok(answer)
    }
    /// A new Attr of no element (Document::createAttribute(NS)) through the
    /// port's Attr nodes.
    fn CreateAttr(&mut self, namespace: String, prefix: String, local_name: String) -> IDLResult<HostObjectRef> {
        self.AttrNode(crate::named_node_map::ElementAttrOperation::Create {
            namespace,
            prefix,
            local_name,
        })?
        .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
    fn Collection(&self, kind: ElementsCollectionKind, query: DOMString) -> IDLResult<HostObjectRef> {
        let result =
            self.host.ElementsCollection(self.receiver, kind, IntoIDLValue::IntoIDLValue(query));
        HostObjectRef::FromValue(FromHostResult(result)?)
    }
    /// The receiver's cached live collection of `kind`, through the port.
    fn LiveCollection(&self, kind: LiveCollectionKind) -> IDLResult<HostObjectRef> {
        HostObjectRef::FromValue(FromHostResult(self.host.LiveCollection(self.receiver, kind))?)
    }
}

/// An `Element?` answer of the port: the element or null.
fn OptionalObject(result: HostResult) -> IDLResult<Option<HostObjectRef>> {
    Ok(match FromHostResult(result)? {
        HostValue::Object(object) => Some(object),
        _ => None,
    })
}

/// The `where` argument of Element::InsertAdjacent (element.cc:9817-9853),
/// matched ASCII case-insensitively: beforebegin inserts before the element
/// (ChildNode before), afterbegin before its first child (prepend),
/// beforeend at its end (append), afterend after it (ChildNode after).
/// Anything else is element.cc:9848-9852's SyntaxError.
fn AdjacentInsertion(position: &DOMString) -> IDLResult<DOMNodeInsertion> {
    let text = position.ToText();
    if text.eq_ignore_ascii_case("beforebegin") {
        Ok(DOMNodeInsertion::Before)
    } else if text.eq_ignore_ascii_case("afterbegin") {
        Ok(DOMNodeInsertion::Prepend)
    } else if text.eq_ignore_ascii_case("beforeend") {
        Ok(DOMNodeInsertion::Append)
    } else if text.eq_ignore_ascii_case("afterend") {
        Ok(DOMNodeInsertion::After)
    } else {
        Err(IDLException::DOM(
            "SyntaxError",
            format!(
                "The value provided ('{text}') is not one of 'beforeBegin', 'afterBegin', \
                 'beforeEnd', or 'afterEnd'."
            ),
        ))
    }
}

/// The ChildNode insertion methods (node.cc Node::before / after /
/// replaceWith).
macro_rules! child_node_insertion {
    () => {
        fn before(&mut self, nodes: Vec<HostValue>) -> IDLResult<()> {
            self.InsertNodes(DOMNodeInsertion::Before, nodes)
        }
        fn after(&mut self, nodes: Vec<HostValue>) -> IDLResult<()> {
            self.InsertNodes(DOMNodeInsertion::After, nodes)
        }
        fn replaceWith(&mut self, nodes: Vec<HostValue>) -> IDLResult<()> {
            self.InsertNodes(DOMNodeInsertion::ReplaceWith, nodes)
        }
    };
}

// ---------------------------------------------------------------- Element

/// `[Reflect]` nullable DOMString attributes of Element (aria_attributes.idl):
/// `getter / setter = "content attribute"`. The setter runs Element::
/// setAttribute, or removeAttribute for null, through the element's own
/// attribute operations.
macro_rules! reflect_nullable_string {
    ($($get:ident / $set:ident = $attribute:literal),* $(,)?) => {
        $(fn $get(&self) -> IDLResult<Option<DOMString>> {
            Ok(self.Node().FindAttribute($attribute).map(|attribute| Text(attribute.value.as_str())))
        }
        fn $set(&mut self, value: Option<DOMString>) -> IDLResult<()> {
            match value {
                Some(value) => self
                    .AttributeOperation(
                        "setAttribute",
                        &[HostValue::String($attribute.into()), Self::StringValue(value)],
                    )
                    .map(drop),
                None => self
                    .AttributeOperation("removeAttribute", &[HostValue::String($attribute.into())])
                    .map(drop),
            }
        })*
    };
}

/// aria_relationship_attributes.idl element reflection:
/// `getter / setter = "content attribute"` for an `Element?` attribute
/// (Element::GetElementAttribute / SetElementAttribute, element.cc:
/// 1378-1516) and `array getter / setter = "content attribute"` for a
/// `FrozenArray<Element>?` one (GetElementArrayAttribute /
/// SetElementArrayAttribute, element.cc:1609-1706; the runtime's
/// idlElementArrayAttribute keeps the cached frozen array). Both read and
/// write the dom owner's explicitly set attr-elements; null removes the
/// content attribute, which clears them.
macro_rules! reflect_elements {
    (single: $($get:ident / $set:ident = $attribute:literal),* ;
     array: $($aget:ident / $aset:ident = $aattribute:literal),* $(,)?) => {
        $(fn $get(&self) -> IDLResult<Option<HostObjectRef>> {
            Ok(self.Reference(self.document.GetElementAttribute(self.index, $attribute)))
        }
        fn $set(&mut self, value: Option<HostObjectRef>) -> IDLResult<()> {
            let Some(value) = value else {
                return self.RemoveReflectedElementAttribute($attribute);
            };
            let element = self.ResolveReflectedElement(value)?;
            self.Mutate(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: self.receiver,
                name: $attribute.into(),
                source_node_id: self.document.Node(element).Id(),
                ..Default::default()
            });
            Ok(())
        })*
        $(fn $aget(&self) -> IDLResult<Option<Vec<HostObjectRef>>> {
            Ok(self
                .document
                .GetAttrAssociatedElements(self.index, $aattribute)
                .map(|elements| elements.into_iter().map(|e| Object(self.document, e)).collect()))
        }
        fn $aset(&mut self, value: Option<Vec<HostObjectRef>>) -> IDLResult<()> {
            let Some(value) = value else {
                return self.RemoveReflectedElementAttribute($aattribute);
            };
            let mut node_ids = Vec::with_capacity(value.len());
            for object in value {
                let element = self.ResolveReflectedElement(object)?;
                node_ids.push(self.document.Node(element).Id());
            }
            self.Mutate(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: self.receiver,
                name: $aattribute.into(),
                node_ids,
                ..Default::default()
            });
            Ok(())
        })*
    };
}

impl NodeBinding<'_> {
    /// An Element argument of an element-reflecting setter (brand-checked
    /// by the generated wrapper).
    fn ResolveReflectedElement(&self, object: HostObjectRef) -> IDLResult<usize> {
        let element = self.Resolve(object)?;
        if self.document.Node(element).Type() != DOMNodeType::kElement {
            return Err(IDLException::TypeError("Failed to convert value to 'Element'.".into()));
        }
        Ok(element)
    }
    /// A null element reflection: Element::removeAttribute (which also
    /// clears the explicitly set attr-elements).
    fn RemoveReflectedElementAttribute(&mut self, attribute: &str) -> IDLResult<()> {
        self.AttributeOperation("removeAttribute", &[HostValue::String(attribute.into())])
            .map(drop)
    }
}

impl ElementImpl for NodeBinding<'_> {
    reflect_elements! {
        single: ariaActiveDescendantElement / setAriaActiveDescendantElement = "aria-activedescendant";
        array:
        ariaActionsElements / setAriaActionsElements = "aria-actions",
        ariaControlsElements / setAriaControlsElements = "aria-controls",
        ariaDescribedByElements / setAriaDescribedByElements = "aria-describedby",
        ariaDetailsElements / setAriaDetailsElements = "aria-details",
        ariaErrorMessageElements / setAriaErrorMessageElements = "aria-errormessage",
        ariaFlowToElements / setAriaFlowToElements = "aria-flowto",
        ariaLabelledByElements / setAriaLabelledByElements = "aria-labelledby",
    }
    parent_node_insertion!();
    child_node_insertion!();
    parent_node_children!();
    // Element::classList (element.cc): the element's [SameObject]
    // DOMTokenList over `class`, a wrapper of the Window's store.
    fn classList(&self) -> IDLResult<HostObjectRef> {
        HostObjectRef::FromValue(FromHostResult(self.host.ClassList(self.receiver))?)
    }
    // Element::part (element.cc:12845-12853): the element's [SameObject]
    // DOMTokenList over `part`, a wrapper of the Window's store. Its
    // updates are setAttribute("part"), so ::part invalidation and
    // exportparts follow the attribute path (PartAttributeChanged).
    fn part(&self) -> IDLResult<HostObjectRef> {
        HostObjectRef::FromValue(FromHostResult(self.host.Part(self.receiver))?)
    }
    // Element::getClientRects / getBoundingClientRect (element.cc): the
    // facade reads the Page's geometry door with the borrow released.
    fn getClientRects(&mut self) -> IDLResult<HostObjectRef> {
        self.node_request = Some(NodeRequest::ClientRects { bounding: false });
        Ok(HostObjectRef { id: 0 })
    }
    fn GetBoundingClientRectForBinding(&mut self) -> IDLResult<HostObjectRef> {
        self.node_request = Some(NodeRequest::ClientRects { bounding: true });
        Ok(HostObjectRef { id: 0 })
    }
    parent_node_queries!();
    elements_collections!();
    // Element::matches / closest (element.cc over SelectorQuery).
    fn matches(&mut self, selectors: DOMString) -> IDLResult<bool> {
        let result = self.host.QuerySelector(
            self.document,
            self.index,
            SelectorQueryOperation::Matches,
            IntoIDLValue::IntoIDLValue(selectors),
        );
        Ok(matches!(FromHostResult(result)?, HostValue::Boolean(true)))
    }
    fn closest(&mut self, selectors: DOMString) -> IDLResult<Option<HostObjectRef>> {
        let result = self.host.QuerySelector(
            self.document,
            self.index,
            SelectorQueryOperation::Closest,
            IntoIDLValue::IntoIDLValue(selectors),
        );
        OptionalObject(result)
    }
    // Element::setPointerCapture / releasePointerCapture /
    // hasPointerCapture (core/dom/element.cc:10091-10131) ask the frame's
    // PointerEventManager; the facade runs the request through the Page's
    // door once the document borrow is released and answers the call.
    fn setPointerCapture(&mut self, pointerId: i32) -> IDLResult<()> {
        self.pointer_capture = Some((crate::doors::PointerCaptureOperation::Set, pointerId));
        Ok(())
    }
    fn releasePointerCapture(&mut self, pointerId: i32) -> IDLResult<()> {
        self.pointer_capture = Some((crate::doors::PointerCaptureOperation::Release, pointerId));
        Ok(())
    }
    fn hasPointerCapture(&mut self, pointerId: i32) -> IDLResult<bool> {
        self.pointer_capture = Some((crate::doors::PointerCaptureOperation::Has, pointerId));
        Ok(false)
    }
    fn namespaceURI(&self) -> IDLResult<Option<DOMString>> {
        Ok(crate::element::NullableName(self.Node().TagQName().NamespaceURI()).map(Text))
    }

    fn prefix(&self) -> IDLResult<Option<DOMString>> {
        Ok(crate::element::NullableName(self.Node().TagQName().Prefix()).map(Text))
    }

    fn localName(&self) -> IDLResult<DOMString> {
        Ok(Text(self.Node().Name()))
    }

    fn tagName(&self) -> IDLResult<DOMString> {
        Ok(Text(crate::node::NodeName(self.document, self.index)))
    }

    // aria_attributes.idl: [Reflect=aria_*] DOMString? attributes (Blink
    // bind_gen reflected nullable strings: FastGetAttribute, null when
    // absent; setAttribute, or removeAttribute for null).
    reflect_nullable_string! {
        ariaAtomic / setAriaAtomic = "aria-atomic",
        ariaAutoComplete / setAriaAutoComplete = "aria-autocomplete",
        ariaBusy / setAriaBusy = "aria-busy",
        ariaBrailleLabel / setAriaBrailleLabel = "aria-braillelabel",
        ariaBrailleRoleDescription / setAriaBrailleRoleDescription = "aria-brailleroledescription",
        ariaChecked / setAriaChecked = "aria-checked",
        ariaColCount / setAriaColCount = "aria-colcount",
        ariaColIndex / setAriaColIndex = "aria-colindex",
        ariaColIndexText / setAriaColIndexText = "aria-colindextext",
        ariaColSpan / setAriaColSpan = "aria-colspan",
        ariaCurrent / setAriaCurrent = "aria-current",
        ariaDescription / setAriaDescription = "aria-description",
        ariaDisabled / setAriaDisabled = "aria-disabled",
        ariaExpanded / setAriaExpanded = "aria-expanded",
        ariaHasPopup / setAriaHasPopup = "aria-haspopup",
        ariaHidden / setAriaHidden = "aria-hidden",
        ariaInvalid / setAriaInvalid = "aria-invalid",
        ariaKeyShortcuts / setAriaKeyShortcuts = "aria-keyshortcuts",
        ariaLabel / setAriaLabel = "aria-label",
        ariaLevel / setAriaLevel = "aria-level",
        ariaLive / setAriaLive = "aria-live",
        ariaModal / setAriaModal = "aria-modal",
        ariaMultiLine / setAriaMultiLine = "aria-multiline",
        ariaMultiSelectable / setAriaMultiSelectable = "aria-multiselectable",
        ariaOrientation / setAriaOrientation = "aria-orientation",
        ariaPlaceholder / setAriaPlaceholder = "aria-placeholder",
        ariaPosInSet / setAriaPosInSet = "aria-posinset",
        ariaPressed / setAriaPressed = "aria-pressed",
        ariaReadOnly / setAriaReadOnly = "aria-readonly",
        ariaRelevant / setAriaRelevant = "aria-relevant",
        ariaRequired / setAriaRequired = "aria-required",
        ariaRoleDescription / setAriaRoleDescription = "aria-roledescription",
        ariaRowCount / setAriaRowCount = "aria-rowcount",
        ariaRowIndex / setAriaRowIndex = "aria-rowindex",
        ariaRowIndexText / setAriaRowIndexText = "aria-rowindextext",
        ariaRowSpan / setAriaRowSpan = "aria-rowspan",
        ariaSelected / setAriaSelected = "aria-selected",
        ariaSetSize / setAriaSetSize = "aria-setsize",
        ariaSort / setAriaSort = "aria-sort",
        ariaValueMax / setAriaValueMax = "aria-valuemax",
        ariaValueMin / setAriaValueMin = "aria-valuemin",
        ariaValueNow / setAriaValueNow = "aria-valuenow",
        ariaValueText / setAriaValueText = "aria-valuetext",
    }

    fn id(&self) -> IDLResult<DOMString> {
        Ok(Text(self.Node().FindAttribute("id").map_or("", |a| a.value.as_str())))
    }

    fn setId(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetNodeAttribute("id", Self::StringValue(value))
    }

    fn className(&self) -> IDLResult<DOMString> {
        Ok(Text(self.Node().FindAttribute("class").map_or("", |a| a.value.as_str())))
    }

    fn setClassName(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetNodeAttribute("className", Self::StringValue(value))
    }

    // cpp: core/dom/element.idl:57,108. The reflected slot name is a
    // DOMString. Keep its exact code units for named slot assignment.
    fn slot(&self) -> IDLResult<DOMString> {
        Ok(DOMString::FromUnits(self.Node().AttributeValueUTF16Slice("slot").unwrap_or_default()))
    }

    fn setSlot(&mut self, value: DOMString) -> IDLResult<()> {
        self.setAttribute(Text("slot"), value)
    }

    fn assignedSlotForBinding(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.ExposedAssignedSlot())
    }

    fn hasAttributes(&mut self) -> IDLResult<bool> {
        Ok(!self.Node().Attributes().is_empty())
    }

    fn getAttributeNamesForBindings(&mut self) -> IDLResult<Vec<DOMString>> {
        Ok(self
            .Node()
            .Attributes()
            .iter()
            .map(|attribute| {
                Text(if attribute.prefix.is_empty() {
                    attribute.local_name.clone()
                } else {
                    format!("{}:{}", attribute.prefix, attribute.local_name)
                })
            })
            .collect())
    }

    fn getAttribute(&mut self, name: DOMString) -> IDLResult<Option<DOMString>> {
        Ok(self
            .QualifiedAttribute(&name.ToText())
            .map(|i| DOMString::FromUnits(&self.Node().AttributesUTF16()[i].value)))
    }

    fn getAttributeNS(&mut self, namespace: Option<DOMString>, local_name: DOMString) -> IDLResult<Option<DOMString>> {
        let namespace = namespace.map(|n| n.ToText()).unwrap_or_default();
        Ok(self
            .AttributeNS(&namespace, &local_name.ToText())
            .map(|i| DOMString::FromUnits(&self.Node().AttributesUTF16()[i].value)))
    }

    // element.cc Element::setAttribute(local_name, value): the name is
    // LowercaseIfNecessary'd (an HTML element folds it, as removeAttribute
    // and toggleAttribute below do) before the attribute is found or added.
    fn setAttribute(&mut self, name: DOMString, value: DOMString) -> IDLResult<()> {
        let name = name.ToText();
        let name = if self.Node().Namespace() == DOMNamespace::kHTML {
            name.to_ascii_lowercase()
        } else {
            name
        };
        self.AttributeOperation("setAttribute", &[HostValue::String(name), Self::StringValue(value)])
            .map(drop)
    }

    // The TrustedType overload: its brand belongs to the Trusted Types
    // bindings, which the generated wrapper cannot see; never selected.
    fn setAttribute_1(&mut self, _name: DOMString, _value: HostObjectRef) -> IDLResult<()> {
        Err(IDLException::NotImplemented)
    }

    fn setAttributeNS(&mut self, namespace: Option<DOMString>, name: DOMString, value: DOMString) -> IDLResult<()> {
        self.AttributeOperation(
            "setAttributeNS",
            &[
                namespace.map_or(HostValue::Null(Default::default()), Self::StringValue),
                HostValue::String(name.ToText()),
                Self::StringValue(value),
            ],
        )
        .map(drop)
    }

    fn setAttributeNS_1(&mut self, _namespace: Option<DOMString>, _name: DOMString, _value: HostObjectRef) -> IDLResult<()> {
        Err(IDLException::NotImplemented)
    }

    fn removeAttribute(&mut self, name: DOMString) -> IDLResult<()> {
        let name = name.ToText();
        let name = if self.Node().Namespace() == DOMNamespace::kHTML {
            name.to_ascii_lowercase()
        } else {
            name
        };
        self.AttributeOperation("removeAttribute", &[HostValue::String(name)])
            .map(drop)
    }

    fn removeAttributeNS(&mut self, namespace: Option<DOMString>, local_name: DOMString) -> IDLResult<()> {
        let namespace = namespace.map(|n| n.ToText()).unwrap_or_default();
        let local_name = local_name.ToText();
        if self.AttributeNS(&namespace, &local_name).is_some() {
            self.Mutate(DOMMutation {
                mutation_type: DOMMutationType::kRemoveAttribute,
                target_node_id: self.receiver,
                name: local_name,
                namespace_uri: namespace,
                ..Default::default()
            });
        }
        Ok(())
    }

    // element.cc Element::toggleAttribute.
    fn toggleAttribute(&mut self, name: DOMString, force: Option<bool>) -> IDLResult<bool> {
        let text = name.ToText();
        if text.is_empty() || text.chars().any(|c| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '/' | '=')) {
            return Err(IDLException::DOM(
                "InvalidCharacterError",
                format!("'{text}' is not a valid attribute name."),
            ));
        }
        let present = self.QualifiedAttribute(&text).is_some();
        let name = if self.Node().Namespace() == DOMNamespace::kHTML {
            text.to_ascii_lowercase()
        } else {
            text
        };
        match (present, force) {
            (false, Some(false)) => Ok(false),
            (false, _) => {
                self.AttributeOperation(
                    "setAttribute",
                    &[HostValue::String(name), HostValue::String(String::new())],
                )?;
                Ok(true)
            }
            (true, Some(true)) => Ok(true),
            (true, _) => {
                self.AttributeOperation("removeAttribute", &[HostValue::String(name)])?;
                Ok(false)
            }
        }
    }

    fn hasAttribute(&mut self, name: DOMString) -> IDLResult<bool> {
        Ok(self.QualifiedAttribute(&name.ToText()).is_some())
    }

    // Element::getAttributeNode / getAttributeNodeNS / setAttributeNode /
    // setAttributeNodeNS / removeAttributeNode (element.cc:8292-8318,
    // 13801-13868, 8123-8146) over the facade's Attr nodes.
    fn getAttributeNode(&mut self, name: DOMString) -> IDLResult<Option<HostObjectRef>> {
        self.AttrNode(crate::named_node_map::ElementAttrOperation::Get { name: name.ToText() })
    }

    fn getAttributeNodeNS(
        &mut self,
        namespace: Option<DOMString>,
        local_name: DOMString,
    ) -> IDLResult<Option<HostObjectRef>> {
        self.AttrNode(crate::named_node_map::ElementAttrOperation::GetNS {
            namespace: namespace.map(|n| n.ToText()).unwrap_or_default(),
            local_name: local_name.ToText(),
        })
    }

    fn setAttributeNode(&mut self, attr: HostObjectRef) -> IDLResult<Option<HostObjectRef>> {
        self.AttrNode(crate::named_node_map::ElementAttrOperation::Set { attr })
    }

    fn setAttributeNodeNS(&mut self, attr: HostObjectRef) -> IDLResult<Option<HostObjectRef>> {
        self.AttrNode(crate::named_node_map::ElementAttrOperation::Set { attr })
    }

    fn removeAttributeNode(&mut self, attr: HostObjectRef) -> IDLResult<HostObjectRef> {
        self.AttrNode(crate::named_node_map::ElementAttrOperation::Remove { attr })?
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }

    fn hasAttributeNS(&mut self, namespace: Option<DOMString>, local_name: DOMString) -> IDLResult<bool> {
        let namespace = namespace.map(|n| n.ToText()).unwrap_or_default();
        Ok(self.AttributeNS(&namespace, &local_name.ToText()).is_some())
    }

    fn innerHTML(&self) -> IDLResult<HostValue> {
        Ok(HostValue::String(crate::serialization::InnerHTML(self.document, self.index)))
    }

    fn setInnerHTML(&mut self, value: HostValue) -> IDLResult<()> {
        self.SetNodeAttribute("innerHTML", value)
    }

    fn outerHTML(&self) -> IDLResult<HostValue> {
        Ok(HostValue::String(crate::serialization::OuterHTML(self.document, self.index)))
    }

    // element.cc Element::setOuterHTML: no parent does nothing; a Document
    // parent cannot take the parsed fragment.
    fn setOuterHTML(&mut self, value: HostValue) -> IDLResult<()> {
        let Some(parent) = self.Node().Parent() else {
            return Ok(());
        };
        if self.document.Node(parent).Type() == DOMNodeType::kDocument {
            return Err(IDLException::DOM(
                "NoModificationAllowedError",
                "This element's parent is of type '#document', which is not an element node.",
            ));
        }
        let (text, units) = match value {
            HostValue::String(text) => (text, None),
            HostValue::String16(units) => (String::from_utf16_lossy(&units), Some(units)),
            _ => (String::new(), None),
        };
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kSetOuterHTML,
            target_node_id: self.receiver,
            value: text,
            utf16_value: units,
            ..Default::default()
        });
        Ok(())
    }

    // element.cc:10003-10008 Element::insertAdjacentElement over
    // Element::InsertAdjacent (element.cc:9817-9853): the parent's
    // InsertBefore(element, this / nextSibling) or this element's
    // InsertBefore(element, firstChild) / AppendChild; null without a
    // parent for beforebegin / afterend.
    fn insertAdjacentElement(&mut self, position: DOMString, element: HostObjectRef) -> IDLResult<Option<HostObjectRef>> {
        let insertion = AdjacentInsertion(&position)?;
        if matches!(insertion, DOMNodeInsertion::Before | DOMNodeInsertion::After)
            && self.Node().Parent().is_none()
        {
            return Ok(None);
        }
        self.InsertNodes(insertion, vec![HostValue::Object(element.clone())])?;
        Ok(Some(element))
    }

    // element.cc:10010-10014 Element::insertAdjacentText: a new Text node
    // of the document through Element::InsertAdjacent.
    fn insertAdjacentText(&mut self, position: DOMString, data: DOMString) -> IDLResult<()> {
        let insertion = AdjacentInsertion(&position)?;
        self.InsertNodes(insertion, vec![Self::StringValue(data)])
    }

    // element.cc:10016-10090 Element::insertAdjacentHTML /
    // InsertAdjacentHTMLInternal: ContextNodeForInsertion
    // (element.cc:9977-10001) picks the parent (beforebegin / afterend;
    // none or a Document parent throws NoModificationAllowedError) or this
    // element; a non-Element context or an HTML <html> context parses as
    // <body>; the DOM owner parses the markup with that context and inserts
    // the fragment (`kInsertAdjacentHTML`).
    fn insertAdjacentHTML(&mut self, position: DOMString, text: HostValue) -> IDLResult<()> {
        let insertion = AdjacentInsertion(&position)?;
        let context = match insertion {
            DOMNodeInsertion::Before | DOMNodeInsertion::After => match self.Node().Parent() {
                Some(parent) if self.document.Node(parent).Type() != DOMNodeType::kDocument => {
                    parent
                }
                _ => {
                    return Err(IDLException::DOM(
                        "NoModificationAllowedError",
                        "The element has no parent.",
                    ));
                }
            },
            _ => self.index,
        };
        let context_node = self.document.Node(context);
        let context = if context_node.Type() != DOMNodeType::kElement
            || context_node.IsHTMLElement("html")
        {
            // element.cc:10031-10038 makes a new HTMLBodyElement of the
            // document as the parsing context; the document's <body> is
            // that context element (a shadow root or fragment parent
            // without one keeps its own node, which parses as its host or
            // as a fragment).
            self.document
                .DocumentElement()
                .and_then(|root| {
                    self.document
                        .Node(root)
                        .Children()
                        .iter()
                        .copied()
                        .find(|child| self.document.Node(*child).IsHTMLElement("body"))
                })
                .unwrap_or(context)
        } else {
            context
        };
        let (text, units) = match text {
            HostValue::String(text) => (text, None),
            HostValue::String16(units) => (String::from_utf16_lossy(&units), Some(units)),
            _ => (String::new(), None),
        };
        self.catch_dom_exception = true;
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kInsertAdjacentHTML,
            target_node_id: self.receiver,
            source_node_id: self.document.Node(context).Id(),
            insertion,
            value: text,
            utf16_value: units,
            ..Default::default()
        });
        Ok(())
    }

    fn firstElementChild(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.FirstElementChild())
    }

    fn lastElementChild(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.LastElementChild())
    }

    fn childElementCount(&self) -> IDLResult<u32> {
        Ok(self.ChildElementCount())
    }

    fn remove(&mut self) -> IDLResult<()> {
        self.RemoveFromParent();
        Ok(())
    }

    fn previousElementSibling(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Reference(self.document.PreviousElementSibling(self.index)))
    }

    fn nextElementSibling(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Reference(self.document.NextElementSibling(self.index)))
    }

    // Wave B2: element.cc Element::attachShadow /
    // OpenShadowRoot (`shadow_root_binding`).
    fn attachShadow(&mut self, init: ShadowRootInit) -> IDLResult<HostObjectRef> {
        self.AttachShadow(init)
    }

    fn OpenShadowRoot(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.OpenShadowRootOf())
    }
}

// ---------------------------------------------------------- CharacterData

impl CharacterDataImpl for NodeBinding<'_> {
    child_node_insertion!();
    fn data(&self) -> IDLResult<DOMString> {
        Ok(DOMString::FromUnits(&self.CharacterDataUnits()))
    }

    // cpp: third_party/blink/renderer/core/dom/character_data.cc:54-60
    // CharacterData::setData. The DOM engine's kSetTextContent on a
    // CharacterData node runs SetDataAndUpdate (replace 0..old length).
    fn setData(&mut self, value: DOMString) -> IDLResult<()> {
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kSetTextContent,
            target_node_id: self.receiver,
            value: value.ToText(),
            utf16_value: value.Units(),
            ..Default::default()
        });
        Ok(())
    }

    fn length(&self) -> IDLResult<u32> {
        Ok(self.CharacterDataUnits().len() as u32)
    }

    // cpp: third_party/blink/renderer/core/dom/character_data.cc:62-75
    fn substringData(&mut self, offset: u32, count: u32) -> IDLResult<DOMString> {
        let units = self.CharacterDataUnits();
        let length = units.len();
        let offset = offset as usize;
        if offset > length {
            return Err(IDLException::DOM(
                "IndexSizeError",
                format!("The offset {offset} is greater than the node's length ({length})."),
            ));
        }
        let end = offset + (count as usize).min(length - offset);
        Ok(DOMString::FromUnits(&units[offset..end]))
    }

    // character_data.cc:77-89 CharacterData::appendData.
    fn appendData(&mut self, data: DOMString) -> IDLResult<()> {
        let length = self.CharacterDataUnits().len() as u32;
        self.ReplaceCharacterData(length, 0, &data)
    }

    // character_data.cc:91-110 CharacterData::insertData.
    fn insertData(&mut self, offset: u32, data: DOMString) -> IDLResult<()> {
        self.ReplaceCharacterData(offset, 0, &data)
    }

    // character_data.cc:112-130 CharacterData::deleteData.
    fn deleteData(&mut self, offset: u32, count: u32) -> IDLResult<()> {
        self.ReplaceCharacterData(offset, count, &DOMString::default())
    }

    fn replaceData(&mut self, offset: u32, count: u32, data: DOMString) -> IDLResult<()> {
        self.ReplaceCharacterData(offset, count, &data)
    }

    fn remove(&mut self) -> IDLResult<()> {
        self.RemoveFromParent();
        Ok(())
    }

    fn previousElementSibling(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Reference(self.document.PreviousElementSibling(self.index)))
    }

    fn nextElementSibling(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Reference(self.document.NextElementSibling(self.index)))
    }
}

// ------------------------------------------------- Text, Comment, PI, CDATA

impl TextImpl for NodeBinding<'_> {
    // text.cc Text::Create with the window's document.
    fn Constructor(&mut self, data: DOMString) -> IDLResult<HostObjectRef> {
        Ok(self.Allocate(DOMMutationType::kCreateText, Some(&data)))
    }

    // cpp: core/dom/text.idl:31.
    fn assignedSlotForBinding(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.ExposedAssignedSlot())
    }

    // text.cc Text::wholeText: the contiguous Text siblings' data.
    fn wholeText(&self) -> IDLResult<DOMString> {
        let is_text = |node: usize| self.document.Node(node).Type() == DOMNodeType::kText;
        let Some(parent) = self.Node().Parent() else {
            return Ok(DOMString::FromUnits(&self.CharacterDataUnits()));
        };
        let siblings = self.document.Node(parent).Children();
        let position = siblings.iter().position(|&n| n == self.index).unwrap_or(0);
        let mut start = position;
        while start > 0 && is_text(siblings[start - 1]) {
            start -= 1;
        }
        let mut end = position + 1;
        while end < siblings.len() && is_text(siblings[end]) {
            end += 1;
        }
        let mut units = Vec::new();
        for &node in &siblings[start..end] {
            let data = self.document.CharacterDataUTF16Slice(node);
            if data.is_empty() {
                units.extend(self.document.Node(node).Data().encode_utf16());
            } else {
                units.extend_from_slice(data);
            }
        }
        Ok(DOMString::FromUnits(&units))
    }

    // text.cc:118-163 Text::splitText: IndexSizeError past the length;
    // otherwise the DOM splits the data at `offset` into a new Text node
    // (the document's next node, [NewObject]) inserted after this one when
    // it has a parent, updating live ranges (DidSplitTextNode).
    fn splitText(&mut self, offset: u32) -> IDLResult<HostObjectRef> {
        let length = self.CharacterDataUnits().len();
        if offset as usize > length {
            return Err(IDLException::DOM(
                "IndexSizeError",
                format!("The offset {offset} is larger than the Text node's length."),
            ));
        }
        let id = self.document.NextNodeId();
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kSplitText,
            target_node_id: self.receiver,
            child_node_id: id,
            offset: offset as usize,
            ..Default::default()
        });
        Ok(HostObjectRef { id })
    }
}

impl CDATASectionImpl for NodeBinding<'_> {}

impl CommentImpl for NodeBinding<'_> {
    fn Constructor(&mut self, data: DOMString) -> IDLResult<HostObjectRef> {
        Ok(self.Allocate(DOMMutationType::kCreateComment, Some(&data)))
    }
}

impl ProcessingInstructionImpl for NodeBinding<'_> {
    fn target(&self) -> IDLResult<DOMString> {
        Ok(Text(self.Node().Name()))
    }
    // processing_instruction.h sheet(): the xml-stylesheet sheet, which a
    // processing instruction only has in an XML document with a loaded
    // style sheet (Rechrom loads none).
    fn sheet(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(None)
    }
}

// ----------------------------------------------------------- DocumentType

// document_type.cc DocumentType: name_, public_id_ and system_id_, which
// the DOM keeps as the doctype node's name and its two identifier slots
// (Document::CreateDocumentType: "public" then "system").
impl DocumentTypeImpl for NodeBinding<'_> {
    child_node_insertion!();
    fn name(&self) -> IDLResult<DOMString> {
        Ok(Text(self.Node().Name()))
    }
    fn publicId(&self) -> IDLResult<DOMString> {
        Ok(Text(self.Node().Attributes().first().map_or("", |a| a.value.as_str())))
    }
    fn systemId(&self) -> IDLResult<DOMString> {
        Ok(Text(self.Node().Attributes().get(1).map_or("", |a| a.value.as_str())))
    }
    // ChildNode::remove (node.cc Node::remove).
    fn remove(&mut self) -> IDLResult<()> {
        self.RemoveFromParent();
        Ok(())
    }
}

// ------------------------------------------------------- DocumentFragment

impl DocumentFragmentImpl for NodeBinding<'_> {
    parent_node_insertion!();
    parent_node_queries!();
    parent_node_children!();
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        Ok(self.Allocate(DOMMutationType::kCreateFragment, None))
    }

    fn getElementById(&mut self, id: DOMString) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.GetElementById(id))
    }

    fn firstElementChild(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.FirstElementChild())
    }

    fn lastElementChild(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.LastElementChild())
    }

    fn childElementCount(&self) -> IDLResult<u32> {
        Ok(self.ChildElementCount())
    }
}

// ---------------------------------------------------------------- Document

impl NodeBinding<'_> {
    fn DocumentElement(&self) -> Option<usize> {
        self.Node()
            .Children()
            .iter()
            .copied()
            .find(|&child| self.document.Node(child).Type() == DOMNodeType::kElement)
    }

    /// The first child of the html element named `name` (document.cc
    /// Document::head / body).
    fn RootChild(&self, names: &[&str]) -> Option<HostObjectRef> {
        let root = self.DocumentElement()?;
        let child = self
            .document
            .Node(root)
            .Children()
            .iter()
            .copied()
            .find(|&child| names.iter().any(|name| self.document.Node(child).IsHTMLElement(name)));
        self.Reference(child)
    }
}

impl DocumentImpl for NodeBinding<'_> {
    parent_node_insertion!();
    parent_node_queries!();
    elements_collections!();
    // Document::getElementsByName (document.cc): the live NameNodeList.
    fn getElementsByName(&mut self, elementName: DOMString) -> IDLResult<HostObjectRef> {
        self.Collection(ElementsCollectionKind::Name, elementName)
    }
    // Document::hasFocus (core/dom/document.cc): the frame's
    // FocusController state, read through the facade's port.
    fn hasFocus(&mut self) -> IDLResult<bool> {
        Ok(self.host.DocumentHasFocus(self.document))
    }
    parent_node_children!();
    // The Document's [SameObject] HTMLCollection attributes (document.cc
    // Document::images / embeds / links / forms / scripts / anchors;
    // plugins is [ImplementedAs=embeds]).
    // Document::all (document.cc:7923-7925).
    fn all(&self) -> IDLResult<HostObjectRef> {
        self.LiveCollection(LiveCollectionKind::All)
    }
    fn images(&self) -> IDLResult<HostObjectRef> {
        self.LiveCollection(LiveCollectionKind::Images)
    }
    fn embeds(&self) -> IDLResult<HostObjectRef> {
        self.LiveCollection(LiveCollectionKind::Embeds)
    }
    fn links(&self) -> IDLResult<HostObjectRef> {
        self.LiveCollection(LiveCollectionKind::Links)
    }
    fn forms(&self) -> IDLResult<HostObjectRef> {
        self.LiveCollection(LiveCollectionKind::Forms)
    }
    fn scripts(&self) -> IDLResult<HostObjectRef> {
        self.LiveCollection(LiveCollectionKind::Scripts)
    }
    fn anchors(&self) -> IDLResult<HostObjectRef> {
        self.LiveCollection(LiveCollectionKind::Anchors)
    }
    // DocumentOrShadowRoot::activeElement: the focused element, else the
    // body (tree_scope.cc AdjustedFocusedElement; document.cc
    // ActiveElement falls back to body()).
    fn activeElement(&self) -> IDLResult<Option<HostObjectRef>> {
        match self.host.ActiveElement(self.document) {
            Some(id) => Ok(Some(HostObjectRef { id })),
            None => DocumentImpl::body(self),
        }
    }
    // Document::currentScriptForBinding (document.cc): the executing
    // script element, null outside one.
    fn currentScriptForBinding(&self) -> IDLResult<HostValue> {
        Ok(match self.host.CurrentScript() {
            Some(id) => HostValue::Object(HostObjectRef { id }),
            None => HostValue::Null(javascript::javascript_runtime::JavaScriptNull),
        })
    }
    // Document::implementation (document.cc): the [SameObject]
    // DOMImplementation.
    fn implementation(&self) -> IDLResult<HostObjectRef> {
        HostObjectRef::FromValue(FromHostResult(self.host.Implementation(self.receiver))?)
    }
    // DocumentOrShadowRoot::getSelection (tree_scope.cc GetSelection).
    fn getSelection(&mut self) -> IDLResult<Option<HostObjectRef>> {
        OptionalObject(self.host.Selection())
    }
    // Document::createRange (document.cc): Range::Create(*this), made by
    // the facade with the document borrow released.
    fn createRange(&mut self) -> IDLResult<HostObjectRef> {
        self.node_request = Some(NodeRequest::CreateRange);
        Ok(HostObjectRef { id: 0 })
    }
    // Document::createTreeWalker / createNodeIterator (document.cc ->
    // TreeWalker::Create / NodeIterator::Create).
    fn createNodeIterator(
        &mut self,
        root: HostObjectRef,
        whatToShow: u32,
        filter: Option<javascript::javascript_runtime::JavaScriptFunction>,
    ) -> IDLResult<HostObjectRef> {
        self.node_request = Some(NodeRequest::CreateTraversal {
            tree_walker: false,
            root,
            what_to_show: whatToShow,
            filter,
        });
        Ok(HostObjectRef { id: 0 })
    }
    fn createTreeWalker(
        &mut self,
        root: HostObjectRef,
        whatToShow: u32,
        filter: Option<javascript::javascript_runtime::JavaScriptFunction>,
    ) -> IDLResult<HostObjectRef> {
        self.node_request = Some(NodeRequest::CreateTraversal {
            tree_walker: true,
            root,
            what_to_show: whatToShow,
            filter,
        });
        Ok(HostObjectRef { id: 0 })
    }
    // Document::write / writeln (document.cc, [CallWith=Isolate]
    // DOMString... text): the facade runs the parser's insertion with the
    // document borrow released.
    fn write(&mut self, text: Vec<DOMString>) -> IDLResult<()> {
        self.node_request = Some(NodeRequest::Write {
            text: text.into_iter().map(IntoIDLValue::IntoIDLValue).collect(),
            newline: false,
        });
        Ok(())
    }
    // Document::createEvent (document.cc): EventFactory in the events
    // area, run by the facade.
    fn createEvent(&mut self, eventType: DOMString) -> IDLResult<HostObjectRef> {
        self.node_request = Some(NodeRequest::CreateEvent {
            event_type: eventType.ToText(),
        });
        Ok(HostObjectRef { id: 0 })
    }
    fn writeln(&mut self, text: Vec<DOMString>) -> IDLResult<()> {
        self.node_request = Some(NodeRequest::Write {
            text: text.into_iter().map(IntoIDLValue::IntoIDLValue).collect(),
            newline: true,
        });
        Ok(())
    }
    // Document::open(isolate, type, replace) (document.cc:4247-4256): `type`
    // is ignored and `replace` only counted
    // (kDocumentOpenTwoArgsWithReplace); the facade runs the open steps with
    // the document borrow released and returns this Document.
    fn open(&mut self, _type: DOMString, _replace: DOMString) -> IDLResult<HostObjectRef> {
        self.node_request = Some(NodeRequest::Open);
        Ok(HostObjectRef { id: self.receiver })
    }
    // Document::open(isolate, url, name, features) (document.cc:4258-4271):
    // LocalDOMWindow::open, which Rechrom does not implement; without a
    // Window Blink throws InvalidAccessError.
    fn open_1(
        &mut self,
        _url: DOMString,
        _name: DOMString,
        _features: DOMString,
    ) -> IDLResult<HostObjectRef> {
        if !self.document.HasDOMWindow() || self.index != self.document.Root() {
            return Err(IDLException::DOM(
                "InvalidAccessError",
                "The document has no window associated.",
            ));
        }
        Err(IDLException::DOM("NotSupportedError", "window.open() is not supported."))
    }
    // Document::close (document.cc:4274-4314), run by the facade with the
    // document borrow released.
    fn close(&mut self) -> IDLResult<()> {
        self.node_request = Some(NodeRequest::Close);
        Ok(())
    }
    // Document::title (document.cc): the canonicalized text of the
    // Document's title element (title_), "" without one.
    fn title(&self) -> IDLResult<DOMString> {
        Ok(Text(self.document.TitleFor(self.index)))
    }
    // Document::setTitle (document.cc), run by the facade with the
    // document borrow released: it may create and insert the title element
    // before setting its text.
    fn setTitle(&mut self, value: DOMString) -> IDLResult<()> {
        self.node_request = Some(NodeRequest::SetTitle {
            title: Self::StringValue(value),
        });
        Ok(())
    }
    // Document::referrer (document.cc): the DocumentLoader's referrer, ""
    // without a loader or without a referrer (document.idl USVString).
    fn referrer(&self) -> IDLResult<DOMString> {
        Ok(Text(self.document.Referrer().to_owned()))
    }
    // Document::characterSet and the two legacy aliases share the actual
    // decoder selection, including overrides from a split byte order mark.
    fn characterSet(&self) -> IDLResult<DOMString> {
        Ok(Text(self.document.EncodingNameFor(self.index).to_owned()))
    }
    // Document::contentType (document.cc:2048-2060) of this Document node:
    // its MIME type (DOMParser's), its loader's, or SuggestedMIMEType.
    fn contentType(&self) -> IDLResult<DOMString> {
        Ok(Text(self.document.ContentType(self.index)))
    }
    // Document::IsPageVisible and hidden (core/dom/document.cc). Detached
    // documents and documents in the unload visibility step are hidden.
    fn hidden(&self) -> IDLResult<bool> {
        use dom::document_parser_lifecycle::DocumentLoadEventProgress;
        Ok(self.index != self.document.Root()
            || !self.document.HasDOMWindow()
            || self.document.LoadEventProgress() >= DocumentLoadEventProgress::UnloadVisibilityChangeInProgress
            || !self.host.IsPageVisible())
    }

    fn visibilityState(&self) -> IDLResult<VisibilityState> {
        Ok(if self.hidden()? { VisibilityState::Hidden } else { VisibilityState::Visible })
    }

    fn visibilityStateAsString(&self) -> IDLResult<DOMString> {
        Ok(Text(self.visibilityState()?.AsStr()))
    }

    fn readyState(&self) -> IDLResult<DocumentReadyState> {
        Ok(match self.document.ReadyState().Name() {
            "loading" => DocumentReadyState::Loading,
            "interactive" => DocumentReadyState::Interactive,
            _ => DocumentReadyState::Complete,
        })
    }

    // document.cc Document::defaultView: the window of the browsing
    // context's document (host object 0).
    fn defaultView(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok((self.document.HasDOMWindow() && self.index == self.document.Root())
            .then_some(HostObjectRef { id: 0 }))
    }

    fn documentElement(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Reference(self.DocumentElement()))
    }

    // document.cc Document::doctype: the first DocumentType child.
    fn doctype(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Reference(
            self.Node()
                .Children()
                .iter()
                .copied()
                .find(|&child| self.document.Node(child).Type() == DOMNodeType::kDocumentType),
        ))
    }

    // core/fullscreen/document_fullscreen.cc DocumentFullscreen::
    // fullscreenEnabled (Fullscreen::FullscreenEnabled): no permissions
    // policy disables fullscreen in this browser.
    fn fullscreenEnabled(&self) -> IDLResult<bool> {
        Ok(true)
    }

    // DocumentFullscreen::fullscreen: whether the Document's top layer
    // holds a fullscreen element.
    fn fullscreen(&self) -> IDLResult<bool> {
        Ok(self.document.HasFullscreenElements())
    }

    // DocumentFullscreen::fullscreenElement
    // (Fullscreen::FullscreenElementForBindingFrom): the topmost element of
    // the fullscreen element stack, null without one.
    fn fullscreenElement(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Reference(self.document.FullscreenElement()))
    }

    // Documents produced by this browser use the standards-mode scrolling
    // model: the root element owns the viewport scroll offset.
    fn scrollingElement(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Reference(self.DocumentElement()))
    }

    fn head(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.RootChild(&["head"]))
    }

    fn body(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.RootChild(&["body", "frameset"]))
    }

    // Document::setBody is not bound yet; the facade keeps its rejection.
    fn setBody(&mut self, _value: Option<HostObjectRef>) -> IDLResult<()> {
        Err(IDLException::NotImplemented)
    }

    fn CreateElementForBinding(&mut self, name: DOMString) -> IDLResult<HostObjectRef> {
        self.CreateElement(None, name, None)
    }

    fn CreateElementForBinding_1(&mut self, name: DOMString, options: HostValue) -> IDLResult<HostObjectRef> {
        self.CreateElement(None, name, Some(options))
    }

    fn createElementNS(&mut self, namespace: Option<DOMString>, name: DOMString) -> IDLResult<HostObjectRef> {
        self.CreateElement(Some(namespace), name, None)
    }

    fn createElementNS_1(&mut self, namespace: Option<DOMString>, name: DOMString, options: HostValue) -> IDLResult<HostObjectRef> {
        self.CreateElement(Some(namespace), name, Some(options))
    }

    fn createDocumentFragment(&mut self) -> IDLResult<HostObjectRef> {
        self.CreateNode("createDocumentFragment", &[])
    }

    fn createTextNode(&mut self, data: DOMString) -> IDLResult<HostObjectRef> {
        self.CreateNode("createTextNode", &[Self::StringValue(data)])
    }

    fn createComment(&mut self, data: DOMString) -> IDLResult<HostObjectRef> {
        self.CreateNode("createComment", &[Self::StringValue(data)])
    }

    // cpp: document.cc:7844-7856 Document::createAttribute: a valid
    // attribute local name (IsValidAttributeLocalName), lowercased in an
    // HTML document (ConvertLocalName, document.cc:1363-1365), as a new
    // Attr of no element in the Window's Attr nodes.
    fn createAttribute(&mut self, local_name: DOMString) -> IDLResult<HostObjectRef> {
        let name = local_name.ToText();
        if !crate::dom_parsing::IsValidAttributeLocalName(&name) {
            return Err(IDLException::DOM(
                "InvalidCharacterError",
                format!("The localName provided ('{name}') contains an invalid character."),
            ));
        }
        let local_name = if crate::document::IsHTMLDocument(self.document, self.receiver) {
            name.to_ascii_lowercase()
        } else {
            name
        };
        self.CreateAttr(String::new(), String::new(), local_name)
    }

    // cpp: document.cc:7858-7879 Document::createAttributeNS.
    fn createAttributeNS(
        &mut self,
        namespace_uri: Option<DOMString>,
        qualified_name: DOMString,
    ) -> IDLResult<HostObjectRef> {
        let namespace = namespace_uri.map(|n| n.ToText()).unwrap_or_default();
        let (prefix, local_name) =
            crate::dom_parsing::ParseQualifiedAttributeName(&namespace, &qualified_name.ToText())?;
        self.CreateAttr(namespace, prefix, local_name)
    }

    // document.cc Document::importNode: (boolean or ImportNodeOptions).
    fn importNode(&mut self, node: HostObjectRef, options: HostValue) -> IDLResult<HostObjectRef> {
        let deep = ImportNodeDeep(&options)?;
        let source = self.Resolve(node)?;
        if self.document.Node(source).Type() == DOMNodeType::kDocument
            || self.document.ShadowHost(source).is_some()
        {
            return Err(IDLException::DOM(
                "NotSupportedError",
                "The node provided is a document or a shadow root, which may not be imported.",
            ));
        }
        let id = self.document.NextNodeId();
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kImportNode,
            target_node_id: self.receiver,
            source_node_id: node.id,
            child_node_id: id,
            bool_value: deep,
            ..Default::default()
        });
        Ok(HostObjectRef { id })
    }

    // cpp: document.cc:1784-1840 Document::adoptNode, for a node of this
    // arena (this frame's Document or one DOMImplementation / DOMParser
    // created; a node of another arena is refused before this binding, see
    // the facade's `cross_document`). A Document is NotSupportedError, a
    // ShadowRoot HierarchyRequestError; the frame-owner check
    // (document.cc:1809-1818) never holds here, because a frame owner's
    // content frame has its own arena, so no Document of this arena is
    // inside it. The kAdoptNode mutation runs the parent's RemoveChild and
    // AdoptIfNeeded.
    fn adoptNode(&mut self, node: HostObjectRef) -> IDLResult<HostObjectRef> {
        let source = self.Resolve(node)?;
        if self.document.Node(source).Type() == DOMNodeType::kDocument {
            return Err(IDLException::DOM(
                "NotSupportedError",
                "The node provided is of type '#document', which may not be adopted.",
            ));
        }
        if self.document.ShadowHost(source).is_some() {
            return Err(IDLException::DOM(
                "HierarchyRequestError",
                "The node provided is a shadow root, which may not be adopted.",
            ));
        }
        self.catch_dom_exception = true;
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kAdoptNode,
            target_node_id: self.receiver,
            child_node_id: node.id,
            ..Default::default()
        });
        Ok(node)
    }

    fn getElementById(&mut self, id: DOMString) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.GetElementById(id))
    }

    fn firstElementChild(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.FirstElementChild())
    }

    fn lastElementChild(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.LastElementChild())
    }

    fn childElementCount(&self) -> IDLResult<u32> {
        Ok(self.ChildElementCount())
    }
}

#[allow(dead_code)]
fn NamespacesUsed() -> [&'static str; 2] {
    [XML_NAMESPACE, XMLNS_NAMESPACE]
}

// SVGGeometryElement::getTotalLength (core/svg/svg_geometry_element.cc) ->
// Path::length (platform/geometry/path.cc), over the facade's path value
// port. Only the path element's geometry is answered (its `d` data parsed
// by the DOM engine); the other geometry elements have no script-side path
// yet and keep the former "not installed" TypeError.
impl SVGGeometryElementImpl for NodeBinding<'_> {
    fn getTotalLength(&mut self) -> IDLResult<f32> {
        let node = self.Node();
        if node.Name() != "path" {
            return Err(IDLException::TypeError("host method is not installed".into()));
        }
        let Some(data) = node.FindAttribute("d").map(|attribute| attribute.value.as_str()) else {
            return Ok(0.0);
        };
        let Some(parsed) = dom::svg_path_parser::ParseSVGPathDefault(data) else {
            return Ok(0.0);
        };
        self.host
            .PathLength(&parsed)
            .ok_or_else(|| IDLException::TypeError("invalid SVG path geometry".into()))
    }

    // SVGGeometryElement::getPointAtLength (svg_geometry_element.cc:
    // 244-276): an empty path throws InvalidStateError; the distance is
    // clamped to [0, Path::length()], then Path::PointAtLength gives the
    // detached SVGPoint. As getTotalLength, only the path element's
    // geometry is answered.
    fn getPointAtLength(&mut self, distance: f32) -> IDLResult<HostObjectRef> {
        let node = self.Node();
        if node.Name() != "path" {
            return Err(IDLException::TypeError("host method is not installed".into()));
        }
        let parsed = node
            .FindAttribute("d")
            .and_then(|attribute| dom::svg_path_parser::ParseSVGPathDefault(&attribute.value))
            .filter(|parsed| !parsed.commands.is_empty());
        let Some(parsed) = parsed else {
            return Err(IDLException::DOM("InvalidStateError", "The element's path is empty."));
        };
        let length = if distance < 0.0 {
            0.0
        } else {
            let total = self
                .host
                .PathLength(&parsed)
                .ok_or_else(|| IDLException::TypeError("invalid SVG path geometry".into()))?;
            distance.min(total)
        };
        let (x, y) = self
            .host
            .PathPointAtLength(&parsed, length)
            .ok_or_else(|| IDLException::TypeError("invalid SVG path geometry".into()))?;
        match FromHostResult(self.host.CreateSVGPoint(x, y))? {
            HostValue::Object(point) => Ok(point),
            _ => Err(IDLException::TypeError("Illegal invocation".into())),
        }
    }
}
