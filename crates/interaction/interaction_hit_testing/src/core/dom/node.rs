// Rechrom glue, not a Chromium class. Blink's HitTestResult holds
// Member<Node>, Member<Element> and Member<Scrollbar> (hit_test_result.h:
// 230-244) and reads them through Node, Element, LayoutObject and Document
// directly (hit_test_result.cc:70-100,203-719). The node is the one
// `dom::Node` / `dom::Element` handle; what Blink reaches from it is kept
// beside it, never inside it:
//
// - `NodeContext` is node->GetDocument() with its frame: the live DOM owner
//   the nodes are read through, the LocalFrame's editing positions and
//   FrameSelection, the image-map path backend and the diagnostics of the
//   query. Its methods are the Node / Element / Document members
//   HitTestResult calls, taking the node.
// - The LayoutObject a node was hit through (`LayoutObjectOwner`) travels
//   as its own value: generated content names its DOM PseudoElement while
//   the LayoutObject is the anonymous box the traversal reached
//   (LayoutObject::NodeForHitTest, layout_object.cc:4547-4600).
//
// `LayoutObjectRef` and `PseudoElementRef` are the static types Blink's
// GetLayoutObject() and DynamicTo<PseudoElement> return; they borrow the
// same owners and add no state.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

use ::layout::queries::hit_test::{LayoutBox, LayoutObject};
use dom::{persistent_document::DOMNodeType, Document};
use foundation::{ CompositorElementId, Persistent, PhysicalOffset, TextDirection};
use layout_style::style::computed_style::ComputedStyle;

use crate::core::layout::hit_test_result::{
    CaretPositionQuery, ElementKind, HitTestPositionData, PseudoKind,
};
use crate::resident::editing_positions::ResidentEditingPositionQueries;

/// The live DOM owner (Blink's Document behind a Node). The one alias every
/// interaction crate names.
pub type InteractionDocument = Rc<RefCell<dom::DOM>>;
/// The LayoutObject a hit node was reached through (Blink's `this` in
/// LayoutObject::UpdateHitTestResult): the LayoutObject itself.
pub type LayoutObjectOwner = Persistent<LayoutObject>;

/// LayoutObject::NodeForHitTest (layout_object.cc:4547-4590) over the real
/// `node_` (LayoutObject::GetNode, layout_object.h:1677-1680): the object's
/// own node, else, for an anonymous object inside generated content, the
/// nearest ancestor's node (the PseudoElement). Returns the LayoutObject
/// whose `node_` that is.
pub fn NodeForHitTestObject(object: &LayoutObject) -> Option<&LayoutObject> {
    use layout_style::style::computed_style_constants::PseudoId;
    if object.DOMNodeHandle().is_some() {
        return Some(object);
    }
    // If we hit the anonymous layoutObjects inside generated content we
    // should actually hit the generated content so walk up to the
    // PseudoElement.
    let mut parent = unsafe { object.Parent().as_ref() };
    if !parent.is_some_and(|parent| {
        matches!(
            parent.StyleRef().StyleType(),
            PseudoId::kPseudoIdAfter
                | PseudoId::kPseudoIdBefore
                | PseudoId::kPseudoIdFirstLetter
                | PseudoId::kPseudoIdInterestButton
                | PseudoId::kPseudoIdMarker
                | PseudoId::kPseudoIdScrollButton
                | PseudoId::kPseudoIdScrollButtonBlockStart
                | PseudoId::kPseudoIdScrollButtonInlineStart
                | PseudoId::kPseudoIdScrollButtonInlineEnd
                | PseudoId::kPseudoIdScrollButtonBlockEnd
                | PseudoId::kPseudoIdScrollMarker
        )
    }) {
        return None;
    }
    while let Some(current) = parent {
        if current.DOMNodeHandle().is_some() {
            return Some(current);
        }
        parent = unsafe { current.Parent().as_ref() };
    }
    None
}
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

/// Node::GetDocument() and its GetFrame(), as hit-test results read their
/// nodes: the live DOM owner, the LocalFrame's editing positions and
/// FrameSelection, the image-map path backend, and the diagnostics of the
/// query that produced the nodes.
pub struct NodeContext {
    pub document: InteractionDocument,
    pub editing: Option<Rc<dyn ResidentEditingPositionQueries>>,
    pub native_paths: Option<Arc<dyn foundation::native_path::NativePathFactory>>,
    pub diagnostics: Rc<HitTestDiagnostics>,
}
impl NodeContext {
    pub fn new(
        document: InteractionDocument,
        editing: Option<Rc<dyn ResidentEditingPositionQueries>>,
        native_paths: Option<Arc<dyn foundation::native_path::NativePathFactory>>,
    ) -> Rc<Self> {
        Rc::new(Self {
            document,
            editing,
            native_paths,
            diagnostics: Rc::new(HitTestDiagnostics::default()),
        })
    }
    /// The same Document read under another query's services.
    pub fn WithServices(
        &self,
        editing: Option<Rc<dyn ResidentEditingPositionQueries>>,
        native_paths: Option<Arc<dyn foundation::native_path::NativePathFactory>>,
    ) -> Rc<Self> {
        Self::new(self.document.clone(), editing, native_paths)
    }

    // Identity and owners.
    /// node->GetDocument() == this Document.
    pub fn Owns(&self, node: dom::Node) -> bool {
        self.document.borrow().GetDocument().ArenaId() == node.ArenaId()
    }
    /// The live node `id` of this Document.
    pub fn NodeForId(&self, id: u64) -> Option<dom::Node> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        Some(document.NodeHandle(document.FindNodeById(id)?))
    }
    /// LayoutObject::GetNode(): the real `node_` of `object`, when it is a
    /// live node of this Document.
    pub fn NodeForLayoutObject(&self, object: &LayoutObject) -> Option<dom::Node> {
        let node = object.DOMNodeHandle()?;
        self.Read(node, |_, _| ())?;
        Some(node)
    }
    /// Node::GetLayoutObject() (node.h): the LayoutObject the
    /// LayoutTreeBuilder attached for `node`. The LayoutObject the query
    /// reached (`near`) and its ancestors answer first; otherwise Node's
    /// `layout_object_` slot, accepted only while it is a managed object
    /// whose `node_` is still `node` (layout_object_dom_node.rs
    /// LayoutObjectFromNode).
    pub fn LayoutObjectFor(
        &self,
        node: dom::Node,
        near: Option<&LayoutObjectOwner>,
    ) -> Option<LayoutObjectOwner> {
        let slot = self.Read(node, |document, index| {
            document.LiveNodeAt(index).LayoutObjectSlot().Get()
        })?;
        let mut object = near.and_then(|near| unsafe { near.Get().as_ref() });
        while let Some(current) = object {
            if current.DOMNodeHandle() == Some(node) {
                return Some(Persistent::from_ptr(
                    current as *const LayoutObject as *mut LayoutObject,
                ));
            }
            object = unsafe { current.Parent().as_ref() };
        }
        let object = slot.cast::<LayoutObject>();
        if object.is_null() || !foundation::IsManagedLayoutAddress(object) {
            return None;
        }
        (unsafe { &*object }.DOMNodeHandle() == Some(node)).then(|| Persistent::from_ptr(object))
    }
    /// The LayoutObject view of an owner.
    pub fn Layout<'a>(&'a self, native: Option<&'a LayoutObjectOwner>) -> Option<LayoutObjectRef<'a>> {
        let native = native?;
        let object = unsafe { native.Get().as_ref() }?;
        Some(LayoutObjectRef {
            context: self,
            native,
            object,
        })
    }

    // DOM reads. Each borrows the live document for one read and checks the
    // node still belongs to it.
    pub fn Read<T>(&self, node: dom::Node, read: impl FnOnce(&Document, usize) -> T) -> Option<T> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let index = node.Index(document)?;
        Some(read(document, index))
    }
    fn NodeAt(&self, node: dom::Node, read: impl FnOnce(&Document, usize) -> Option<usize>) -> Option<dom::Node> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let index = read(document, node.Index(document)?)?;
        Some(document.NodeHandle(index))
    }
    fn NodeById(&self, id: Option<u64>) -> Option<dom::Node> {
        self.NodeForId(id?)
    }
    /// Node::GetComputedStyle: the LayoutObject's style, else the element's
    /// resolved style.
    pub fn WithStyle<T>(
        &self,
        node: dom::Node,
        layout: Option<&LayoutObjectOwner>,
        read: impl FnOnce(&ComputedStyle) -> T,
    ) -> Option<T> {
        if let Some(layout) = self.Layout(layout) {
            return Some(read(layout.object.StyleRef()));
        }
        self.Read(node, |document, index| {
            document
                .ResolvedStyleFor(index)
                .and_then(|style| style.ComputedStyle())
                .map(read)
        })
        .flatten()
    }
    pub fn FastGetAttribute(&self, node: dom::Node, name: &str) -> Option<String> {
        self.Read(node, |document, index| {
            document
                .Node(index)
                .FindAttribute(name)
                .map(|a| a.value.clone())
        })
        .flatten()
    }
    pub fn IsHTMLElement(&self, node: dom::Node, name: &str) -> bool {
        self.Read(node, |document, index| document.Node(index).IsHTMLElement(name))
            .unwrap_or(false)
    }
    pub fn IsElementNode(&self, node: dom::Node) -> bool {
        self.Read(node, |document, index| document.Node(index).Type() == DOMNodeType::kElement)
            .unwrap_or(false)
    }
    pub fn IsTextNode(&self, node: dom::Node) -> bool {
        self.Read(node, |document, index| document.Node(index).Type() == DOMNodeType::kText)
            .unwrap_or(false)
    }
    /// DynamicTo<Element>(node).
    pub fn Element(&self, node: dom::Node) -> Option<dom::Element> {
        let owner = self.document.borrow();
        node.AsElement(owner.GetDocument())
    }
    /// FlatTreeTraversal::Parent.
    pub fn FlatTreeParent(&self, node: dom::Node) -> Option<dom::Node> {
        self.NodeAt(node, |document, index| document.FlatTreeParent(index))
    }
    /// FlatTreeTraversal::ParentElement.
    pub fn FlatTreeParentElement(&self, node: dom::Node) -> Option<dom::Element> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        document.ElementHandle(document.FlatTreeParentElement(node.Index(document)?)?)
    }
    /// DynamicTo<PseudoElement>(node).
    pub fn Pseudo(&self, node: dom::Node) -> Option<PseudoElementRef> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let facts = document.PseudoElementFacts(node.Index(document)?)?;
        Some(PseudoElementRef {
            originating: document.NodeHandle(facts.originating_element),
            facts,
        })
    }
    /// Node::ContainingShadowRoot.
    pub fn ContainingShadowRoot(&self, node: dom::Node) -> Option<ShadowRoot> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let root = document.ContainingShadowRoot(node.Index(document)?)?;
        Some(ShadowRoot {
            host: document.ShadowHost(root).map(|host| document.NodeHandle(host)),
            user_agent: document.ShadowRootMode(root)
                == Some(dom::persistent_document::DOMShadowRootMode::kUserAgent),
        })
    }
    /// Node::OwnerShadowHost.
    pub fn OwnerShadowHost(&self, node: dom::Node) -> Option<dom::Node> {
        self.NodeAt(node, |document, index| document.OwnerShadowHost(index))
    }
    pub fn IsInShadowTree(&self, node: dom::Node) -> bool {
        self.Read(node, |document, index| document.IsInShadowTree(index))
            .unwrap_or(false)
    }
    /// IsEditable(node) (editing_utilities), as HitTestResult reads it.
    pub fn IsEditable(&self, node: dom::Node) -> bool {
        self.Read(node, |document, index| document.IsEditableForEditing(index))
            .unwrap_or(false)
    }
    /// The editing position helpers HitTestResult::GetPosition calls
    /// (PositionWithAffinity(node, 0), MostForward/BackwardCaretPosition,
    /// FirstPositionInOrBeforeNode), answered by the frame's editing owner.
    pub fn CaretPosition(&self, node: dom::Node, query: CaretPositionQuery) -> PositionWithAffinity {
        self.Read(node, |_, _| ())?;
        let Some(queries) = self.editing.as_ref() else {
            self.diagnostics
                .Set(Some(ResidentCursorCapability::EditingPositionOwner));
            return None;
        };
        PositionWithAffinityValue::Retain(queries.CaretPosition(node.Id(), query))
    }
    /// The display-lock fact Node::CanStartSelection reads.
    pub fn LockedAncestorPreventingPaint(&self, node: dom::Node) -> bool {
        self.Read(node, |document, index| document.LockedAncestorPreventingPaintForEditing(index))
            .unwrap_or(false)
    }
    /// The node class's override of the virtual Node::CanStartSelection.
    pub fn CanStartSelectionOverride(
        &self,
        node: dom::Node,
    ) -> dom::persistent_document::CanStartSelectionOverride {
        self.Read(node, |document, index| document.CanStartSelectionOverride(index))
            .unwrap_or(dom::persistent_document::CanStartSelectionOverride::Node)
    }

    // Element members (hit_test_result.cc:203-280,282-301,316-434,705-718).
    /// The element classes HitTestResult distinguishes.
    pub fn Kind(&self, element: dom::Element) -> ElementKind {
        use dom::persistent_document::DOMHitTestElementKind as Native;
        use ElementKind as Kind;
        self.Read(element.into(), |document, index| match document.HitTestElementKind(index) {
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
    /// The HTML element title and its direction (hit_test_result.cc:396-421);
    /// `layout` is the element's LayoutObject.
    pub fn DirectionalTitle(
        &self,
        element: dom::Element,
        layout: Option<&LayoutObjectOwner>,
    ) -> Option<(String, TextDirection)> {
        let direction = self.WithStyle(element.into(), layout, |style| style.Direction());
        self.Read(element.into(), |document, index| {
            document.HitTestDirectionalTitle(index, direction)
        })
        .flatten()
    }
    /// Element::title.
    pub fn Title(&self, element: dom::Element) -> Option<String> {
        self.Read(element.into(), |document, index| document.ElementTitleForHitTest(index))
            .flatten()
    }
    pub fn Alt(&self, element: dom::Element) -> Option<String> {
        self.FastGetAttribute(element.into(), "alt")
    }
    /// Element::ImageSourceURL.
    pub fn ImageSourceURL(&self, element: dom::Element) -> String {
        self.Read(element.into(), |document, index| document.ImageSourceURLForHitTest(index))
            .unwrap_or_default()
    }
    /// Element::HrefURL.
    pub fn HrefURL(&self, element: dom::Element) -> Url {
        self.Read(element.into(), |document, index| {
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
    pub fn TextContent(&self, element: dom::Element) -> String {
        self.Read(element.into(), |document, index| document.NodeTextContentForHitTest(index))
            .unwrap_or_default()
    }
    pub fn IsLiveLink(&self, element: dom::Element) -> bool {
        self.IsLink(element)
    }
    pub fn IsLink(&self, element: dom::Element) -> bool {
        self.Read(element.into(), |document, index| document.IsLinkForEditing(index))
            .unwrap_or(false)
    }
    pub fn IsDisabledOrReadOnly(&self, element: dom::Element) -> bool {
        self.Read(element.into(), |document, index| {
            document.IsDisabledOrReadOnlyForHitTest(index)
        })
        .unwrap_or(false)
    }
    /// HTMLInputElement::IsTextField / HTMLTextAreaElement.
    pub fn IsTextField(&self, element: dom::Element) -> bool {
        self.Read(element.into(), |document, index| {
            document.Node(index).IsHTMLElement("textarea")
                || document
                    .InputType(index)
                    .is_some_and(dom::persistent_document::DOMInputType::IsTextFieldInputType)
        })
        .unwrap_or(false)
    }
    /// HTMLMapElement::ImageElement / HTMLAreaElement::ImageElement.
    pub fn ImageElement(&self, element: dom::Element) -> Option<dom::Node> {
        let id = self
            .Read(element.into(), |document, _| {
                document.ImageElementForMapOrArea(element.Id())
            })
            .flatten();
        self.NodeById(id)
    }
    /// HTMLImageElement's map (LayoutImage::ImageMap's owner).
    pub fn ImageMap(&self, element: dom::Element) -> Option<HTMLMapElement> {
        let map = self
            .Read(element.into(), |document, _| document.ImageMapForImage(element.Id()))
            .flatten()?;
        Some(HTMLMapElement { map })
    }
    /// HTMLMapElement::AreaForPoint.
    pub fn AreaForPoint(
        &self,
        map: &HTMLMapElement,
        point: &PhysicalOffset,
        layout: LayoutObjectRef<'_>,
    ) -> Option<dom::Node> {
        let factory = self
            .native_paths
            .as_ref()
            .expect("resident image-map path backend");
        let id = {
            let owner = self.document.borrow();
            owner.GetDocument().ImageMapAreaForPoint(
                map.map,
                *point,
                layout.ImageMapContainer(),
                factory.as_ref(),
            )
        };
        self.NodeById(id)
    }
    /// DynamicTo<HTMLMediaElement>.
    pub fn Media(&self, element: dom::Element) -> Option<Rc<HTMLMediaElement>> {
        let node = element.into();
        if !(self.IsHTMLElement(node, "video") || self.IsHTMLElement(node, "audio")) {
            return None;
        }
        self.Read(node, |document, index| {
            Rc::new(HTMLMediaElement(document.MediaElementState(index)))
        })
    }

    // Document members.
    /// Document::GetFrame().
    pub fn Frame(&self) -> Option<FrameRef> {
        if self.editing.is_none() {
            self.diagnostics
                .Set(Some(ResidentCursorCapability::EditingPositionOwner));
        }
        self.editing
            .as_ref()
            .map(|queries| Rc::new(LocalFrame(queries.clone())))
    }
    /// Document::CompleteURL.
    pub fn CompleteURL(&self, value: &str) -> Url {
        let owner = self.document.borrow();
        Some(KURL::ForDocumentURL(owner.GetDocument().CompleteURLValue(value)))
    }
    /// Document::DisallowInvalidation scope. Hit-test reads never invalidate.
    pub fn DisallowInvalidation(&self) -> InvalidationDisallowedScope {
        InvalidationDisallowedScope
    }
}
pub struct InvalidationDisallowedScope;

/// The Node::CanStartSelection facts of one node read through its Document
/// and LayoutObject (node.cc:2038-2063).
pub struct SelectionStartNodeFacts<'a> {
    pub context: &'a NodeContext,
    pub node: dom::Node,
    pub layout: Option<LayoutObjectOwner>,
}
impl crate::core::dom::node_hit_test::SelectionStartNode for SelectionStartNodeFacts<'_> {
    fn CanStartSelectionOverride(&self) -> dom::persistent_document::CanStartSelectionOverride {
        self.context.CanStartSelectionOverride(self.node)
    }
    fn LockedAncestorPreventingPaint(&self) -> bool {
        self.context.LockedAncestorPreventingPaint(self.node)
    }
    fn IsEditable(&self) -> bool {
        self.context.IsEditable(self.node)
    }
    fn IsLinkAnchorElement(&self) -> bool {
        (self.context.IsHTMLElement(self.node, "a") || self.context.IsHTMLElement(self.node, "area"))
            && self
                .context
                .Read(self.node, |document, index| document.IsLinkForEditing(index))
                .unwrap_or(false)
    }
    fn LayoutSelectionStyle(&self) -> Option<(style_values::EUserSelect, style_values::EUserDrag)> {
        self.context.Layout(self.layout.as_ref()).map(|layout| {
            (
                layout.object.StyleRef().UsedUserSelect(),
                layout.object.StyleRef().UserDrag(),
            )
        })
    }
    fn FlatTreeParentForSelection(
        &self,
    ) -> Option<Box<dyn crate::core::dom::node_hit_test::SelectionStartNode + '_>> {
        let parent = self.context.FlatTreeParent(self.node)?;
        let layout = self.context.LayoutObjectFor(parent, self.layout.as_ref());
        Some(Box::new(SelectionStartNodeFacts {
            context: self.context,
            node: parent,
            layout,
        }))
    }
}

/// DynamicTo<PseudoElement>(node): the pseudo facts and its originating
/// element.
pub struct PseudoElementRef {
    originating: dom::Node,
    facts: dom::persistent_document::DOMPseudoElementFacts,
}
impl PseudoElementRef {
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
    pub fn UltimateOriginatingElement(&self) -> dom::Node {
        self.originating
    }
    pub fn InnerNodeForHitTesting(&self) -> dom::Node {
        self.UltimateOriginatingElement()
    }
    pub fn SupportsHitTesting(&self) -> bool {
        self.facts.SupportsHitTesting()
    }
}

/// Node::GetLayoutObject(), with the LayoutObject reads HitTestResult makes.
#[derive(Clone, Copy)]
pub struct LayoutObjectRef<'a> {
    context: &'a NodeContext,
    native: &'a LayoutObjectOwner,
    object: &'a LayoutObject,
}
impl<'a> LayoutObjectRef<'a> {
    pub fn Object(self) -> &'a LayoutObject {
        self.object
    }
    pub fn Owner(self) -> &'a LayoutObjectOwner {
        self.native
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
    /// The debug lifecycle check of GetPosition: the object needs no layout.
    pub fn IsPrePaintClean(self) -> bool {
        !self.object.NeedsLayout()
    }
    /// LayoutObject::PositionForPoint, answered by the frame's editing owner
    /// over the same native node. `node` is the object's DOM node, which
    /// must still be live.
    pub fn PositionForPoint(self, node: dom::Node, point: &PhysicalOffset) -> PositionWithAffinity {
        self.context.Read(node, |_, _| ())?;
        let Some(queries) = self.context.editing.as_ref() else {
            self.context
                .diagnostics
                .Set(Some(ResidentCursorCapability::EditingPositionOwner));
            return None;
        };
        PositionWithAffinityValue::Retain(queries.PositionForPoint(self.native, point))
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
            foundation::DynamicTo::<::layout::queries::hit_test::LayoutInputReplaced>(self.object)
                .as_ref()
        }?;
        let content = image.ImageResource().CachedImage()?;
        Some(Rc::new(ImageResourceContent(content)))
    }
    /// ScrollableAreaTraversal over the object's LayoutObject ancestors.
    pub fn ScrollableAreaIds(self) -> impl Iterator<Item = CompositorElementId> + 'a {
        ::layout::result::NativeHitTestCursor::ForObject(self.object)
            .ScrollableAreas()
            .map(|area| area.GetScrollElementId())
    }
    /// LayoutObject::UpdateHitTestResult (layout_object.h:2237): the object
    /// updates the result with its node when NodeForHitTest is not null.
    pub fn HasNodeForHitTest(self) -> bool {
        NodeForHitTestObject(self.object).is_some()
    }
}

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

/// ShadowRoot: its mode and host.
pub struct ShadowRoot {
    host: Option<dom::Node>,
    user_agent: bool,
}
impl ShadowRoot {
    pub fn IsUserAgent(&self) -> bool {
        self.user_agent
    }
    pub fn Host(&self) -> dom::Node {
        self.host.expect("resident shadow host")
    }
}

/// HTMLMapElement, reached from its HTMLImageElement.
pub struct HTMLMapElement {
    map: u64,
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
pub struct Scrollbar(Persistent<::layout::object::Scrollbar>);
impl Scrollbar {
    pub fn new(owner: Persistent<::layout::object::Scrollbar>) -> Self {
        Self(owner)
    }
    pub fn Owner(&self) -> &Persistent<::layout::object::Scrollbar> {
        &self.0
    }
    /// Always the owner; Option for the EventHandler callers that predate
    /// the concrete Scrollbar.
    pub fn NativeScrollbarOwner(&self) -> Option<&Persistent<::layout::object::Scrollbar>> {
        Some(&self.0)
    }
}
