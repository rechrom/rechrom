// Rechrom glue, not a Chromium class: Blink's HitTestResult holds
// Member<Node>, Member<Element> and Member<Scrollbar> (hit_test_result.h:
// 230-244) and reads them through Node, Element, LayoutObject and Document
// directly (hit_test_result.cc:70-100,203-719). Rechrom's DOM keeps one node
// arena, so a hit node names (live document owner, node id, DOM identity)
// plus the native layout::input::Node that roots its LayoutObject, and reads
// the DOM and Layout at each call. Nothing is copied into the handle.
//
// The views below (`ElementRef`, `LayoutObjectRef`, `DocumentRef`,
// `PseudoElementRef`) are the static types Blink's DynamicTo<Element>,
// GetLayoutObject(), GetDocument() and DynamicTo<PseudoElement> return; they
// borrow the same node and add no state.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

use ::layout::input::Node as NativeNode;
use ::layout::views::hit_test::{LayoutBox, LayoutObject};
use dom::{persistent_document::DOMNodeType, Document};
use foundation::{gfx, CompositorElementId, Persistent, PhysicalOffset, TextDirection};
use layout_style::style::computed_style::ComputedStyle;

use crate::core::layout::hit_test_result::{
    CaretPositionQuery, ElementKind, HitTestPositionData, PseudoKind,
};
use crate::resident::editing_positions::ResidentEditingPositionQueries;

/// The live DOM owner hit nodes read.
pub type InteractionDocument = Rc<RefCell<dom::DOM>>;
/// Blink's Member<Node>.
pub type NodeRef = Rc<Node>;
pub type ScrollbarRef = Rc<Scrollbar>;
pub type ImageRef = Rc<Image>;
pub type ImageContentRef = Rc<ImageResourceContent>;
pub type FrameRef = Rc<LocalFrame>;
pub type Url = Option<Rc<KURL>>;
pub type PositionWithAffinity = Option<Rc<PositionWithAffinityValue>>;

/// A source capability the current translation does not provide yet. A query
/// that reaches one is rejected as a whole instead of publishing a guess.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResidentCursorCapability {
    CursorImage,
    ScrollbarCursor,
    DetachedNode,
    EditingPositionOwner,
}

#[derive(Clone, Debug)]
pub struct ResidentCursorImageFailure {
    pub resource_id: u64,
    pub kind: std::io::ErrorKind,
    pub message: String,
}

/// Query-local diagnostics shared by every node one query produces.
#[derive(Default)]
pub struct HitTestDiagnostics {
    capability: Cell<Option<ResidentCursorCapability>>,
    image_failures: RefCell<Vec<ResidentCursorImageFailure>>,
}
impl HitTestDiagnostics {
    pub fn Get(&self) -> Option<ResidentCursorCapability> {
        self.capability.get()
    }
    pub fn Set(&self, value: Option<ResidentCursorCapability>) {
        self.capability.set(value)
    }
    /// Records the first missing capability only.
    pub fn Gap(&self, capability: ResidentCursorCapability) {
        if self.capability.get().is_none() {
            self.capability.set(Some(capability));
        }
    }
    pub fn Check(&self) -> Result<(), ResidentCursorCapability> {
        self.capability.get().map_or(Ok(()), Err)
    }
    pub fn ImageFailure(&self, failure: ResidentCursorImageFailure) {
        // A query-local list, drained when the caller receives its result.
        self.image_failures.borrow_mut().push(failure);
    }
    pub fn TakeImageFailures(&self) -> Vec<ResidentCursorImageFailure> {
        std::mem::take(&mut *self.image_failures.borrow_mut())
    }
}

/// What a node reaches through Node::GetDocument().GetFrame() besides the DOM
/// and Layout: the LocalFrame's editing positions and FrameSelection, the
/// image-map path backend, and the diagnostics of the query that made it.
pub struct NodeContext {
    pub editing: Option<Rc<dyn ResidentEditingPositionQueries>>,
    pub native_paths: Option<Arc<dyn foundation::native_path::NativePathFactory>>,
    pub diagnostics: Rc<HitTestDiagnostics>,
}
impl NodeContext {
    pub fn new(
        editing: Option<Rc<dyn ResidentEditingPositionQueries>>,
        native_paths: Option<Arc<dyn foundation::native_path::NativePathFactory>>,
    ) -> Rc<Self> {
        Rc::new(Self {
            editing,
            native_paths,
            diagnostics: Rc::new(HitTestDiagnostics::default()),
        })
    }
}

/// Blink's Node, as HitTestResult holds it.
#[derive(Clone)]
pub struct Node {
    document: InteractionDocument,
    id: u64,
    identity: u128,
    native: Option<Persistent<NativeNode>>,
    context: Rc<NodeContext>,
}

impl Node {
    /// The DOM node a native layout::input::Node stands for. A generated
    /// node without its own DOM node names its hit-test owner.
    pub fn ForNative(
        document: &InteractionDocument,
        native: &NativeNode,
        context: Rc<NodeContext>,
    ) -> Option<Self> {
        let (id, identity) = {
            let owner = document.borrow();
            let doc = owner.GetDocument();
            let id = if doc.FindNodeById(native.InputId()).is_some() {
                native.InputId()
            } else {
                native.InputHitTestNodeOwner()?
            };
            (id, doc.NodeHandle(doc.FindNodeById(id)?).Identity())
        };
        Some(Self {
            document: document.clone(),
            id,
            identity,
            native: Some(unsafe { Persistent::from_ptr(native as *const _ as *mut NativeNode) }),
            context,
        })
    }
    /// A live DOM node by id, with the native owner Layout attached to it.
    pub fn ForId(
        document: &InteractionDocument,
        id: u64,
        native: Option<Persistent<NativeNode>>,
        context: Rc<NodeContext>,
    ) -> Option<Self> {
        let identity = {
            let owner = document.borrow();
            let doc = owner.GetDocument();
            doc.NodeHandle(doc.FindNodeById(id)?).Identity()
        };
        Some(Self {
            document: document.clone(),
            id,
            identity,
            native,
            context,
        })
    }
    /// The same node read under another query's services.
    pub fn WithContext(&self, context: Rc<NodeContext>) -> Self {
        Self {
            context,
            ..self.clone()
        }
    }
    fn Ref(self) -> NodeRef {
        Rc::new(self)
    }
    /// Another node of the same document. Its native owner is found among
    /// this node's native ancestors, else through Layout's attachment index.
    pub fn ForDOMId(&self, id: u64) -> Option<Self> {
        let identity = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            document.NodeHandle(document.FindNodeById(id)?).Identity()
        };
        let mut native = self
            .native
            .as_ref()
            .and_then(|node| unsafe { node.Get().as_ref() });
        let native = loop {
            let Some(node) = native else { break None };
            if node.InputId() == id {
                break Some(unsafe { Persistent::from_ptr(node as *const _ as *mut NativeNode) });
            }
            native = unsafe { (node.parentNode() as *mut NativeNode).as_ref() };
        };
        let native = native.or_else(|| self.context.editing.as_ref()?.NodeOwner(id));
        Some(Self {
            id,
            identity,
            native,
            ..self.clone()
        })
    }

    // Identity and owners.
    pub fn DocumentOwner(&self) -> &InteractionDocument {
        &self.document
    }
    pub fn Context(&self) -> &Rc<NodeContext> {
        &self.context
    }
    pub fn Diagnostics(&self) -> &HitTestDiagnostics {
        &self.context.diagnostics
    }
    /// Canonical DOM owner identity.
    pub fn DOMIdentity(&self) -> u128 {
        self.identity
    }
    pub fn DOMNodeId(&self) -> Option<u64> {
        Some(self.id)
    }
    pub fn NativeNodeOwner(&self) -> Option<&Persistent<NativeNode>> {
        self.native.as_ref()
    }
    /// Node::GetLayoutObject.
    pub fn GetLayoutObject(&self) -> Option<&LayoutObject> {
        let node = self
            .native
            .as_ref()
            .and_then(|node| unsafe { node.Get().as_ref() })?;
        unsafe { node.GetLayoutObject().as_ref() }
    }

    // DOM reads. Each borrows the live document for one read and checks the
    // node is still the one this handle names.
    pub fn Read<T>(&self, read: impl FnOnce(&Document, usize) -> T) -> Option<T> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let index = document.FindNodeById(self.id)?;
        (document.NodeHandle(index).Identity() == self.identity).then(|| read(document, index))
    }
    /// Node::GetComputedStyle: the LayoutObject's style, else the element's
    /// resolved style.
    pub fn WithStyle<T>(&self, read: impl FnOnce(&ComputedStyle) -> T) -> Option<T> {
        if let Some(object) = self.GetLayoutObject() {
            return Some(read(object.StyleRef()));
        }
        self.Read(|document, index| {
            document
                .ResolvedStyleFor(index)
                .and_then(|style| style.ComputedStyle())
                .map(read)
        })
        .flatten()
    }
    pub fn FastGetAttribute(&self, name: &str) -> Option<String> {
        self.Read(|document, index| {
            document
                .Node(index)
                .FindAttribute(name)
                .map(|a| a.value.clone())
        })
        .flatten()
    }
    pub fn IsHTMLElement(&self, name: &str) -> bool {
        self.Read(|document, index| document.Node(index).IsHTMLElement(name))
            .unwrap_or(false)
    }
    pub fn IsElementNode(&self) -> bool {
        self.Read(|document, index| document.Node(index).Type() == DOMNodeType::kElement)
            .unwrap_or(false)
    }
    pub fn IsTextNode(&self) -> bool {
        self.Read(|document, index| document.Node(index).Type() == DOMNodeType::kText)
            .unwrap_or(false)
    }
    fn ParentValue(&self, element: bool) -> Option<Self> {
        let id = self
            .Read(|document, index| {
                let parent = if element {
                    document.FlatTreeParentElement(index)
                } else {
                    document.FlatTreeParent(index)
                }?;
                Some(document.Node(parent).Id())
            })
            .flatten()?;
        self.ForDOMId(id)
    }
    fn PseudoFacts(&self) -> Option<dom::persistent_document::DOMPseudoElementFacts> {
        self.Read(|document, index| document.PseudoElementFacts(index))
            .flatten()
    }

    // Source: hit_test_result.cc:203-280,282-301,316-434,705-718
    pub fn Element(&self) -> Option<ElementRef<'_>> {
        self.IsElementNode().then_some(ElementRef(self))
    }
    pub fn Layout(&self) -> Option<LayoutObjectRef<'_>> {
        self.GetLayoutObject()
            .map(|object| LayoutObjectRef { node: self, object })
    }
    pub fn Document(&self) -> DocumentRef<'_> {
        DocumentRef(self)
    }
    /// FlatTreeTraversal::Parent.
    pub fn FlatTreeParent(&self) -> Option<NodeRef> {
        self.ParentValue(false).map(Self::Ref)
    }
    /// FlatTreeTraversal::ParentElement.
    pub fn FlatTreeParentElement(&self) -> Option<NodeRef> {
        self.ParentValue(true).map(Self::Ref)
    }
    /// The same node as a SelectionStartNode parent walk.
    pub fn FlatTreeParentNode(&self) -> Option<Node> {
        self.ParentValue(false)
    }
    pub fn Pseudo(&self) -> Option<PseudoElementRef<'_>> {
        self.PseudoFacts().map(|facts| PseudoElementRef { node: self, facts })
    }
    pub fn ContainingShadowRoot(&self) -> Option<Rc<ShadowRoot>> {
        let (id, user_agent) = self
            .Read(|document, index| {
                let root = document.ContainingShadowRoot(index)?;
                Some((
                    document.Node(root).Id(),
                    document.ShadowRootMode(root)
                        == Some(dom::persistent_document::DOMShadowRootMode::kUserAgent),
                ))
            })
            .flatten()?;
        Some(Rc::new(ShadowRoot {
            node: self.ForDOMId(id)?,
            user_agent,
        }))
    }
    pub fn OwnerShadowHost(&self) -> Option<NodeRef> {
        let id = self
            .Read(|document, index| {
                document
                    .OwnerShadowHost(index)
                    .map(|host| document.Node(host).Id())
            })
            .flatten()?;
        self.ForDOMId(id).map(Self::Ref)
    }
    pub fn IsInShadowTree(&self) -> bool {
        self.Read(|document, index| document.IsInShadowTree(index))
            .unwrap_or(false)
    }
    /// IsEditable(node) (editing_utilities), as HitTestResult reads it.
    pub fn IsEditable(&self) -> bool {
        self.Read(|document, index| document.IsEditableForEditing(index))
            .unwrap_or(false)
    }
    /// The editing position helpers HitTestResult::GetPosition calls
    /// (PositionWithAffinity(node, 0), MostForward/BackwardCaretPosition,
    /// FirstPositionInOrBeforeNode), answered by the frame's editing owner.
    pub fn CaretPosition(&self, query: CaretPositionQuery) -> PositionWithAffinity {
        self.Read(|_, _| ())?;
        let Some(queries) = self.context.editing.as_ref() else {
            self.context
                .diagnostics
                .Set(Some(ResidentCursorCapability::EditingPositionOwner));
            return None;
        };
        PositionWithAffinityValue::Retain(queries.CaretPosition(self.id, query))
    }
    /// ScrollableAreaTraversal over the node's LayoutObject ancestors.
    pub fn ScrollableAreaIds(&self) -> Box<dyn Iterator<Item = CompositorElementId> + '_> {
        let Some(object) = self.GetLayoutObject() else {
            return Box::new(std::iter::empty());
        };
        Box::new(
            ::layout::output::NativeHitTestCursor::ForObject(object)
                .ScrollableAreas()
                .map(|area| area.GetScrollElementId()),
        )
    }
    /// The display-lock fact Node::CanStartSelection reads.
    pub fn LockedAncestorPreventingPaint(&self) -> bool {
        self.Read(|document, index| document.LockedAncestorPreventingPaintForEditing(index))
            .unwrap_or(false)
    }
}

// Source: node.cc:2038-2063 (Node::CanStartSelection).
impl crate::core::dom::node_hit_test::SelectionStartNode for Node {
    fn LockedAncestorPreventingPaint(&self) -> bool {
        Node::LockedAncestorPreventingPaint(self)
    }
    fn IsEditable(&self) -> bool {
        Node::IsEditable(self)
    }
    fn LayoutSelectionStyle(&self) -> Option<(foundation::EUserSelect, foundation::EUserDrag)> {
        self.GetLayoutObject().map(|object| {
            (
                object.StyleRef().UsedUserSelect(),
                object.StyleRef().UserDrag(),
            )
        })
    }
    fn FlatTreeParentForSelection(
        &self,
    ) -> Option<Box<dyn crate::core::dom::node_hit_test::SelectionStartNode + '_>> {
        self.FlatTreeParentNode().map(|node| Box::new(node) as _)
    }
}

/// DynamicTo<Element>(node).
#[derive(Clone, Copy)]
pub struct ElementRef<'a>(&'a Node);
impl<'a> ElementRef<'a> {
    pub fn GetNode(self) -> &'a Node {
        self.0
    }
    /// The element classes HitTestResult distinguishes.
    pub fn Kind(self) -> ElementKind {
        use dom::persistent_document::DOMHitTestElementKind as Native;
        use ElementKind as Kind;
        self.0
            .Read(|document, index| match document.HitTestElementKind(index) {
                Some(Native::Html) => Kind::Html,
                Some(Native::Image) => Kind::Image,
                Some(Native::InputImage) => Kind::InputImage,
                Some(Native::Input) => Kind::Input,
                Some(Native::TextArea) => Kind::TextArea,
                Some(Native::Embed) => Kind::Embed,
                Some(Native::Object) => Kind::Object,
                Some(Native::Area) => Kind::Area,
                Some(Native::Map) => Kind::Map,
                Some(Native::Media) => Kind::Media,
                _ => Kind::Other,
            })
            .unwrap_or(Kind::Other)
    }
    /// The HTML element title and its direction (hit_test_result.cc:396-421).
    pub fn DirectionalTitle(self) -> Option<(String, TextDirection)> {
        let direction = self.0.WithStyle(|style| style.Direction());
        self.0
            .Read(|document, index| document.HitTestDirectionalTitle(index, direction))
            .flatten()
    }
    /// Element::title.
    pub fn Title(self) -> Option<String> {
        self.0
            .Read(|document, index| document.ElementTitleForHitTest(index))
            .flatten()
    }
    pub fn Alt(self) -> Option<String> {
        self.0.FastGetAttribute("alt")
    }
    /// Element::ImageSourceURL.
    pub fn ImageSourceURL(self) -> String {
        self.0
            .Read(|document, index| document.ImageSourceURLForHitTest(index))
            .unwrap_or_default()
    }
    /// Element::HrefURL.
    pub fn HrefURL(self) -> Url {
        self.0
            .Read(|document, index| {
                document.HrefAttributeForHitTest(index).map(|value| {
                    document.CompleteURLValue(
                        value.trim_matches(|c| matches!(c, '\t' | '\n' | '\x0c' | '\r' | ' ')),
                    )
                })
            })
            .flatten()
            .map(KURL::ForDocumentURL)
    }
    /// Node::textContent.
    pub fn TextContent(self) -> String {
        self.0
            .Read(|document, index| document.NodeTextContentForHitTest(index))
            .unwrap_or_default()
    }
    pub fn IsLiveLink(self) -> bool {
        self.IsLink()
    }
    pub fn IsLink(self) -> bool {
        self.0
            .Read(|document, index| document.IsLinkForEditing(index))
            .unwrap_or(false)
    }
    pub fn IsDisabledOrReadOnly(self) -> bool {
        self.0
            .Read(|document, index| document.IsDisabledOrReadOnlyForHitTest(index))
            .unwrap_or(false)
    }
    /// HTMLInputElement::IsTextField / HTMLTextAreaElement.
    pub fn IsTextField(self) -> bool {
        self.0
            .Read(|document, index| {
                document.Node(index).IsHTMLElement("textarea")
                    || document
                        .InputType(index)
                        .is_some_and(dom::persistent_document::DOMInputType::IsTextFieldInputType)
            })
            .unwrap_or(false)
    }
    /// HTMLMapElement::ImageElement / HTMLAreaElement::ImageElement.
    pub fn ImageElement(self) -> Option<NodeRef> {
        let id = self
            .0
            .Read(|document, _| document.ImageElementForMapOrArea(self.0.id))
            .flatten()?;
        self.0.ForDOMId(id).map(Node::Ref)
    }
    /// HTMLImageElement's map (LayoutImage::ImageMap's owner).
    pub fn ImageMap(self) -> Option<Rc<HTMLMapElement>> {
        let map = self
            .0
            .Read(|document, _| document.ImageMapForImage(self.0.id))
            .flatten()?;
        Some(Rc::new(HTMLMapElement {
            node: self.0.clone(),
            map,
        }))
    }
    /// DynamicTo<HTMLMediaElement>.
    pub fn Media(self) -> Option<Rc<HTMLMediaElement>> {
        if !(self.0.IsHTMLElement("video") || self.0.IsHTMLElement("audio")) {
            return None;
        }
        self.0.Read(|document, index| {
            Rc::new(HTMLMediaElement(document.MediaElementState(index)))
        })
    }
}

/// DynamicTo<PseudoElement>(node).
pub struct PseudoElementRef<'a> {
    node: &'a Node,
    facts: dom::persistent_document::DOMPseudoElementFacts,
}
impl PseudoElementRef<'_> {
    pub fn Kind(&self) -> PseudoKind {
        use layout_style::style::computed_style_constants::PseudoId;
        match self.facts.pseudo_id {
            PseudoId::kPseudoIdBefore => PseudoKind::Before,
            PseudoId::kPseudoIdAfter => PseudoKind::After,
            PseudoId::kPseudoIdMarker => PseudoKind::Marker,
            PseudoId::kPseudoIdCheckMark => PseudoKind::CheckMark,
            _ => PseudoKind::Other,
        }
    }
    pub fn UltimateOriginatingElement(&self) -> NodeRef {
        let id = self
            .node
            .Read(|document, _| document.Node(self.facts.originating_element).Id())
            .expect("originating element");
        self.node
            .ForDOMId(id)
            .map(Node::Ref)
            .expect("live originating element")
    }
    pub fn InnerNodeForHitTesting(&self) -> NodeRef {
        self.UltimateOriginatingElement()
    }
    pub fn SupportsHitTesting(&self) -> bool {
        self.facts.SupportsHitTesting()
    }
}

/// Node::GetLayoutObject(), with the LayoutObject reads HitTestResult makes.
#[derive(Clone, Copy)]
pub struct LayoutObjectRef<'a> {
    node: &'a Node,
    object: &'a LayoutObject,
}
impl<'a> LayoutObjectRef<'a> {
    pub fn Object(self) -> &'a LayoutObject {
        self.object
    }
    pub fn IsImage(self) -> bool {
        self.object.IsImage()
    }
    pub fn IsSVGImage(self) -> bool {
        self.object.IsSVGImage()
    }
    pub fn IsBox(self) -> bool {
        self.object.IsBox()
    }
    pub fn IsMedia(self) -> bool {
        self.object.IsMedia()
    }
    pub fn LockedAncestorPreventingPaint(self) -> bool {
        self.object.HasLockedAncestorPreventingPaint()
    }
    pub fn ChildPaintBlockedByDisplayLock(self) -> bool {
        self.object.ChildPaintBlockedByDisplayLock()
    }
    /// LayoutObject::PositionForPoint, answered by the frame's editing owner
    /// over the same native node.
    pub fn PositionForPoint(self, point: &PhysicalOffset) -> PositionWithAffinity {
        self.node.Read(|_, _| ())?;
        let node = self.node.native.as_ref()?;
        let Some(queries) = self.node.context.editing.as_ref() else {
            self.node
                .context
                .diagnostics
                .Set(Some(ResidentCursorCapability::EditingPositionOwner));
            return None;
        };
        PositionWithAffinityValue::Retain(queries.PositionForPoint(node, point))
    }
    pub fn Direction(self) -> TextDirection {
        self.object.StyleRef().Direction()
    }
    fn Box(self) -> Option<&'a LayoutBox> {
        unsafe { foundation::DynamicTo::<LayoutBox>(self.object).as_ref() }
    }
    /// LayoutBox::AbsoluteContentQuad.
    pub fn AbsoluteContentQuad(self) -> gfx::QuadF {
        self.Box()
            .map(|box_| box_.AbsoluteContentQuad(Default::default()))
            .unwrap_or_default()
    }
    /// The LayoutBox facts HTMLAreaElement::PointInArea reads.
    pub fn ImageMapContainer(self) -> foundation::native_path::ImageMapContainer {
        foundation::native_path::ImageMapContainer {
            effective_zoom: self.object.StyleRef().EffectiveZoom(),
            border_box: self
                .Box()
                .map(|box_| gfx::RectF::from(box_.PhysicalBorderBoxRect())),
        }
    }
    /// LayoutImageResource::CachedImage of a LayoutImage.
    pub fn ImageContent(self) -> Option<ImageContentRef> {
        if !self.object.IsLayoutImage() || self.object.IsSVGImage() {
            return None;
        }
        let image = unsafe {
            foundation::DynamicTo::<::layout::views::hit_test::LayoutInputReplaced>(self.object)
                .as_ref()
        }?;
        let content = image.ImageResource().CachedImage()?;
        Some(Rc::new(ImageResourceContent(content)))
    }
    /// LayoutObject::UpdateHitTestResult (layout_object.h:2237).
    pub fn UpdateHitTestResult(
        self,
        point: PhysicalOffset,
    ) -> Option<crate::core::layout::hit_test_result::HitTestNodeAndPosition> {
        if self.object.NodeForHitTest().is_null() {
            return None;
        }
        Some(crate::core::layout::hit_test_result::HitTestNodeAndPosition {
            node: Rc::new(self.node.clone()),
            point,
        })
    }
}

/// Node::GetDocument().
#[derive(Clone, Copy)]
pub struct DocumentRef<'a>(&'a Node);
impl DocumentRef<'_> {
    /// The debug lifecycle check of GetPosition: the node needs no layout.
    pub fn IsPrePaintClean(self) -> bool {
        self.0
            .GetLayoutObject()
            .is_none_or(|object| !object.NeedsLayout())
    }
    /// Document::GetFrame().
    pub fn Frame(self) -> Option<FrameRef> {
        if self.0.context.editing.is_none() {
            self.0
                .context
                .diagnostics
                .Set(Some(ResidentCursorCapability::EditingPositionOwner));
        }
        self.0
            .context
            .editing
            .as_ref()
            .map(|queries| Rc::new(LocalFrame(queries.clone())))
    }
    /// Document::CompleteURL.
    pub fn CompleteURL(self, value: &str) -> Url {
        self.0
            .Read(|document, _| document.CompleteURLValue(value))
            .map(KURL::ForDocumentURL)
    }
    /// Document::DisallowInvalidation scope. Hit-test reads never invalidate.
    pub fn DisallowInvalidation(self) -> InvalidationDisallowedScope {
        InvalidationDisallowedScope
    }
}
pub struct InvalidationDisallowedScope;

/// The LocalFrame of a hit node's document, as HitTestResult::IsSelected
/// reads it (FrameSelection::Contains).
pub struct LocalFrame(Rc<dyn ResidentEditingPositionQueries>);
impl LocalFrame {
    pub fn SelectionContains(&self, point: &PhysicalOffset) -> bool {
        self.0.SelectionContains(point)
    }
    pub fn EditingQueries(&self) -> &Rc<dyn ResidentEditingPositionQueries> {
        &self.0
    }
}

/// ShadowRoot.
pub struct ShadowRoot {
    node: Node,
    user_agent: bool,
}
impl ShadowRoot {
    pub fn IsUserAgent(&self) -> bool {
        self.user_agent
    }
    pub fn Host(&self) -> NodeRef {
        let id = self
            .node
            .Read(|document, index| {
                document
                    .ShadowHost(index)
                    .map(|host| document.Node(host).Id())
            })
            .flatten()
            .expect("resident shadow host");
        self.node
            .ForDOMId(id)
            .map(Node::Ref)
            .expect("live shadow host")
    }
}

/// HTMLMapElement, reached from its HTMLImageElement.
pub struct HTMLMapElement {
    node: Node,
    map: u64,
}
impl HTMLMapElement {
    /// HTMLMapElement::AreaForPoint.
    pub fn AreaForPoint(
        &self,
        point: &PhysicalOffset,
        layout: LayoutObjectRef<'_>,
    ) -> Option<NodeRef> {
        let factory = self
            .node
            .context
            .native_paths
            .as_ref()
            .expect("resident image-map path backend");
        let id = self
            .node
            .Read(|document, _| {
                document.ImageMapAreaForPoint(
                    self.map,
                    *point,
                    layout.ImageMapContainer(),
                    factory.as_ref(),
                )
            })
            .flatten()?;
        self.node.ForDOMId(id).map(Node::Ref)
    }
}

/// HTMLMediaElement's source state.
pub struct HTMLMediaElement(Rc<dom::persistent_document::HTMLMediaElementState>);
pub enum MediaSrcObject {
    Stream(Option<Rc<dyn dom::persistent_document::DOMMediaStreamDescriptor>>),
    Source(Option<Rc<dyn dom::persistent_document::DOMMediaSourceHandle>>),
}
impl HTMLMediaElement {
    pub fn CurrentSrc(&self) -> Url {
        let owner = self.0.current_src.borrow().clone()?;
        Some(Rc::new(KURL {
            string: owner.as_str().to_owned(),
        }))
    }
    pub fn SrcObject(&self) -> MediaSrcObject {
        match self.0.src_object.borrow().clone() {
            dom::persistent_document::DOMMediaSrcObject::Stream(value) => {
                MediaSrcObject::Stream(value)
            }
            dom::persistent_document::DOMMediaSrcObject::Source(value) => {
                MediaSrcObject::Source(value)
            }
        }
    }
}

/// ImageResourceContent, as the LayoutImage's resource holds it.
pub struct ImageResourceContent(pub Rc<dyn image_resource::ImageResourceContentLease>);
impl ImageResourceContent {
    pub fn ErrorOccurred(&self) -> bool {
        self.0.ErrorOccurred()
    }
    pub fn HasImage(&self) -> bool {
        self.0.HasImage()
    }
    pub fn GetImage(&self) -> Option<ImageRef> {
        self.0.HasImage().then(|| {
            Rc::new(Image {
                content: self.0.clone(),
            })
        })
    }
    pub fn IsAutomaticUpgrade(&self) -> bool {
        self.0.IsAutomaticUpgrade()
    }
    /// ImageResourceContent::Url; the lease retains the ResourceRequest URL.
    pub fn Url(&self) -> Url {
        Some(Rc::new(KURL {
            string: self.0.Url(),
        }))
    }
}

/// The decoded Image of an ImageResourceContent.
pub struct Image {
    content: Rc<dyn image_resource::ImageResourceContentLease>,
}
impl Image {
    pub fn Content(&self) -> &Rc<dyn image_resource::ImageResourceContentLease> {
        &self.content
    }
}

/// KURL, as HitTestResult returns it: the completed URL's string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KURL {
    string: String,
}
impl KURL {
    pub fn ForDocumentURL(value: Rc<dom::document_base_url::DocumentURLValue>) -> Rc<Self> {
        Rc::new(Self {
            string: value.AsStr().to_owned(),
        })
    }
    pub fn GetString(&self) -> &str {
        &self.string
    }
}

/// PositionWithAffinity, the DOM position value the editing owner returns.
pub struct PositionWithAffinityValue(HitTestPositionData);
impl PositionWithAffinityValue {
    pub fn Retain(value: Option<HitTestPositionData>) -> PositionWithAffinity {
        value.map(|value| Rc::new(Self(value)))
    }
    pub fn Value(&self) -> HitTestPositionData {
        self.0
    }
}

/// Scrollbar, the exact native owner the overflow-control query selected.
pub struct Scrollbar(Persistent<::layout::scroll::Scrollbar>);
impl Scrollbar {
    pub fn new(owner: Persistent<::layout::scroll::Scrollbar>) -> Self {
        Self(owner)
    }
    pub fn Owner(&self) -> &Persistent<::layout::scroll::Scrollbar> {
        &self.0
    }
    /// Always the owner; Option for the EventHandler callers that predate
    /// the concrete Scrollbar.
    pub fn NativeScrollbarOwner(&self) -> Option<&Persistent<::layout::scroll::Scrollbar>> {
        Some(&self.0)
    }
}
