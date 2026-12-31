/*
 * Copyright (C) 2006, 2008, 2011 Apple Inc. All rights reserved.
 * Copyright (C) 2012 Nokia Corporation and/or its subsidiary(-ies)
 *
 * This library is free software; you can redistribute it and/or modify it
 * under the terms of the GNU Library General Public License as published by
 * the Free Software Foundation; either version 2 of the License, or (at your
 * option) any later version.
 * This library is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE. See the GNU Library General Public License
 * for more details. You should have received a copy along with this library;
 * see COPYING.LIB. If not, write to the Free Software Foundation, Inc.,
 * 51 Franklin Street, Fifth Floor, Boston, MA 02110-1301, USA.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/layout/hit_test_result.h:1-264
// Source: third_party/blink/renderer/core/layout/hit_test_result.cc:1-721
// Rust modules replace source includes, export annotations and namespaces.

use std::cell::{Ref, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use foundation::{ CompositorElementId, PhysicalOffset, PhysicalRect, TextDirection};

use super::hit_test_location::HitTestLocation;
use super::hit_test_request::{HitTestRequest, ListBasedHitTestBehavior};
use crate::ui::gfx::geometry::quad_f::QuadFHitTestExt;

// Source: hit_test_result.h:47-59,230-244
// Member<Node> / Member<Element> are the one dom::Node / dom::Element
// handle. What Blink reaches from the node (node->GetDocument() and its
// frame, node->GetLayoutObject()) is kept beside it: the Document as
// `NodeContext`, the LayoutObject as `LayoutObjectOwner` (core/dom/node.rs).
pub use crate::core::dom::node::{
    FrameRef, HTMLMapElement, HTMLMediaElement, Image, ImageContentRef, ImageRef,
    ImageResourceContent, InteractionDocument, LayoutObjectOwner, LayoutObjectRef, LocalFrame,
    MediaSrcObject, NodeContext, PositionWithAffinity,
    PseudoElementRef, Scrollbar, ScrollbarRef, ShadowRoot, Url, KURL,
};
pub use ::layout::values::{
    EditingPositionAnchorType as HitTestPositionAnchor, EditingTextAffinity as HitTestTextAffinity,
};

/// Blink's PositionWithAffinity (hit_test_result.cc:203-280) names a live
/// anchor Node. An absent position is None, never a second null anchor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitTestPositionData {
    pub node: dom::Node,
    pub offset: usize,
    pub anchor: HitTestPositionAnchor,
    pub affinity: HitTestTextAffinity,
}

impl HitTestPositionData {
    /// A selection callback may reenter layout or replace the Document.
    /// Validate both the arena and ownerDocument before using a local id.
    pub fn IndexIn(self, document: &dom::Document) -> Option<usize> {
        let index = self.node.Index(document)?;
        (document.NodeDocumentHandle(index) == document.RootHandle()).then_some(index)
    }

    pub fn ResolveIn(self, document: &dom::Document) -> Option<::layout::values::EditingPositionWithAffinity> {
        self.IndexIn(document)?;
        Some(::layout::values::EditingPositionWithAffinity {
            position: ::layout::values::EditingPosition::WithAnchor(
                self.node.Id(), self.offset, self.anchor,
            ),
            affinity: self.affinity,
        })
    }
}

// Source: hit_test_result.cc:224-244,550-554
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PseudoKind {
    Before,
    Marker,
    After,
    CheckMark,
    Other,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementKind {
    Html,
    Image,
    InputImage,
    Input,
    TextArea,
    Embed,
    Object,
    Area,
    Map,
    Media,
    Other,
}
impl ElementKind {
    pub fn IsHtml(self) -> bool {
        self != Self::Other
    }
    pub fn IsInput(self) -> bool {
        matches!(self, Self::Input | Self::InputImage)
    }
}

// Source: hit_test_result.cc:221-244,273-278
// These are requests to the existing editing owner, retaining its returned
// PositionWithAffinity rather than constructing a parallel editing model.
#[derive(Clone, Copy, Debug)]
pub enum CaretPositionQuery {
    NodeOffsetZeroDefaultAffinity,
    FirstMostForward,
    LastMostBackward,
    FirstInOrBefore,
}

#[derive(Clone)]
pub struct HitTestNode {
    pub node: dom::Node,
    pub layout_object: Option<LayoutObjectOwner>,
    pub document: Rc<NodeContext>,
}
impl HitTestNode {
    /// `node` of `document`, with the LayoutObject Layout attached to it
    /// (found from `near`'s LayoutObject ancestors, else Node's layout_object_).
    pub fn ForNode(
        document: &Rc<NodeContext>,
        node: dom::Node,
        near: Option<&LayoutObjectOwner>,
    ) -> Self {
        Self {
            node,
            layout_object: document.LayoutObjectFor(node, near),
            document: document.clone(),
        }
    }
    // Node::GetDocument() and Node::GetLayoutObject() of the hit node, and
    // the Node reads its callers make, answered by its live Document.
    pub fn Context(&self) -> &Rc<NodeContext> {
        &self.document
    }
    /// The same hit read under another query's diagnostics scope.
    pub fn WithContext(&self, context: Rc<NodeContext>) -> Self {
        Self {
            node: self.node,
            layout_object: self.layout_object.clone(),
            document: context,
        }
    }
    pub fn GetLayoutObject(&self) -> Option<&::layout::queries::hit_test::LayoutObject> {
        self.document
            .Layout(self.layout_object.as_ref())
            .map(|layout| layout.Object())
    }
    pub fn Id(&self) -> u64 {
        self.node.Id()
    }
    pub fn IsEditable(&self) -> bool {
        self.document.IsEditable(self.node)
    }
    pub fn IsElementNode(&self) -> bool {
        self.document.IsElementNode(self.node)
    }
    pub fn IsHTMLElement(&self, name: &str) -> bool {
        self.document.IsHTMLElement(self.node, name)
    }
    pub fn IsTextNode(&self) -> bool {
        self.document.IsTextNode(self.node)
    }
    pub fn Element(&self) -> Option<dom::Element> {
        self.document.Element(self.node)
    }
    pub fn FastGetAttribute(&self, name: &str) -> Option<String> {
        self.document.FastGetAttribute(self.node, name)
    }
    pub fn WithStyle<T>(&self, read: impl FnOnce(&layout_style::style::computed_style::ComputedStyle) -> T) -> Option<T> {
        self.document.WithStyle(self.node, self.layout_object.as_ref(), read)
    }
    pub fn Read<T>(&self, read: impl FnOnce(&dom::Document, usize) -> T) -> Option<T> {
        self.document.Read(self.node, read)
    }
    pub fn Diagnostics(&self) -> &Rc<crate::core::dom::node::HitTestDiagnostics> {
        &self.document.diagnostics
    }
    /// FlatTreeTraversal::ParentElement, with its LayoutObject.
    pub fn FlatTreeParentElement(&self) -> Option<Self> {
        let parent = self.document.FlatTreeParentElement(self.node)?.AsNode();
        Some(Self::ForNode(&self.document, parent, self.layout_object.as_ref()))
    }
    /// The Node::CanStartSelection facts of this node (node.cc:2038-2063).
    pub fn SelectionFacts(&self) -> crate::core::dom::node::SelectionStartNodeFacts<'_> {
        crate::core::dom::node::SelectionStartNodeFacts {
            context: &self.document,
            node: self.node,
            layout: self.layout_object.clone(),
        }
    }
    /// HTMLAreaElement::ImageElement of this element, as a hit node.
    pub fn ImageElement(&self) -> Option<Self> {
        let image = self.document.ImageElement(self.Element()?)?;
        Some(Self::ForNode(&self.document, image, None))
    }
}

// The cc::Region AddNodeToListBasedTestResult(region) reads (hit_test_result.h
// :193; layout_inline.cc:671-688 builds it): the paint_shape region the
// path factory creates, with union and containment.
pub struct HitTestRegion(pub Box<dyn paint_shape::path_hit_test::PaintHitTestRegion>);
impl HitTestRegion {
    pub fn Contains(&self, rect: &gfx::Rect) -> bool {
        self.0.contains(rect)
    }
    pub fn Union(&mut self, rect: gfx::Rect) {
        self.0.union(rect);
    }
}

// Source: hit_test_result.h:65,257; hit_test_result.cc:570,666-684
// The source linked hash set's insertion order and identity uniqueness are
// preserved with a vector plus an identity index. Each entry keeps the
// LayoutObject and Document its node was hit through.
#[derive(Clone, Default)]
pub struct NodeSet {
    entries: Vec<HitTestNode>,
    identities: HashSet<u128>,
}
impl NodeSet {
    fn insert(&mut self, node: HitTestNode) {
        if self.identities.insert(node.node.Identity()) {
            self.entries.push(node);
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = &dom::Node> {
        self.entries.iter().map(|entry| &entry.node)
    }
    /// The hit a node of the set was reached through.
    pub fn Hit(&self, node: dom::Node) -> Option<&HitTestNode> {
        self.entries.iter().find(|entry| entry.node == node)
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

pub type HitTestResultRequest<'a, L> = HitTestRequest<'a, L, dom::Node>;

// Source: hit_test_result.h:61-65,227-257
pub struct HitTestResult<'a, L: ?Sized> {
    hit_test_request_: HitTestResultRequest<'a, L>,
    cacheable_: bool,
    /// inner_node_->GetDocument() with its frame.
    document_: Option<Rc<NodeContext>>,
    inner_node_: Option<dom::Node>,
    inner_element_: Option<dom::Element>,
    inner_possibly_pseudo_node_: Option<dom::Node>,
    /// The LayoutObject inner_possibly_pseudo_node_ was hit through.
    inner_layout_object_: Option<LayoutObjectOwner>,
    point_in_inner_node_frame_: PhysicalOffset,
    local_point_: PhysicalOffset,
    inner_url_element_: Option<dom::Element>,
    scrollbar_: Option<ScrollbarRef>,
    is_over_embedded_content_view_: bool,
    is_over_resizer_: bool,
    is_over_scroll_corner_: bool,
    list_based_test_result_: RefCell<Option<NodeSet>>,
}

// Source: hit_test_result.cc:70-93
fn HasImageSourceURL(
    document: &NodeContext,
    node: dom::Node,
    layout: Option<LayoutObjectRef<'_>>,
) -> bool {
    let kind = document.Element(node).map(|element| document.Kind(element));
    if matches!(kind, Some(ElementKind::Image | ElementKind::InputImage)) {
        return true;
    }
    let Some(layout) = layout else {
        return false;
    };
    if layout.IsImage() && matches!(kind, Some(ElementKind::Embed | ElementKind::Object)) {
        return true;
    }
    if layout.IsSVGImage() {
        return true;
    }
    false
}

// Source: hit_test_result.cc:97-100
impl<L: ?Sized> Default for HitTestResult<'_, L> {
    fn default() -> Self {
        Self {
            hit_test_request_: HitTestRequest::new(
                HitTestRequest::<L, dom::Node>::kReadOnly
                    | HitTestRequest::<L, dom::Node>::kActive,
                None,
            ),
            cacheable_: true,
            document_: None,
            inner_node_: None,
            inner_element_: None,
            inner_possibly_pseudo_node_: None,
            inner_layout_object_: None,
            point_in_inner_node_frame_: PhysicalOffset::default(),
            local_point_: PhysicalOffset::default(),
            inner_url_element_: None,
            scrollbar_: None,
            is_over_embedded_content_view_: false,
            is_over_resizer_: false,
            is_over_scroll_corner_: false,
            list_based_test_result_: RefCell::new(None),
        }
    }
}

impl<'a, L: ?Sized> HitTestResult<'a, L> {
    // Source: hit_test_result.cc:102-107
    pub fn new(request: &HitTestResultRequest<'a, L>, location: &HitTestLocation) -> Self {
        Self {
            hit_test_request_: request.clone(),
            point_in_inner_node_frame_: *location.Point(),
            ..Self::default()
        }
    }
}
// Source: hit_test_result.cc:109-127
impl<L: ?Sized> Clone for HitTestResult<'_, L> {
    fn clone(&self) -> Self {
        Self {
            hit_test_request_: self.hit_test_request_.clone(),
            cacheable_: self.cacheable_,
            document_: self.document_.clone(),
            inner_node_: self.inner_node_,
            inner_element_: self.inner_element_,
            inner_possibly_pseudo_node_: self.inner_possibly_pseudo_node_,
            inner_layout_object_: self.inner_layout_object_.clone(),
            point_in_inner_node_frame_: self.point_in_inner_node_frame_,
            local_point_: self.local_point_,
            inner_url_element_: self.inner_url_element_,
            scrollbar_: self.scrollbar_.clone(),
            is_over_embedded_content_view_: self.is_over_embedded_content_view_,
            is_over_resizer_: self.is_over_resizer_,
            is_over_scroll_corner_: self.is_over_scroll_corner_,
            list_based_test_result_: RefCell::new(self.list_based_test_result_.borrow().clone()),
        }
    }
}
// Source: hit_test_result.cc:129,176-184
// Rc fields and the live request borrows express the source GC edges; Rust
// destruction releases the same retained identities.

fn SameOwner<T: ?Sized>(a: &Option<Rc<T>>, b: &Option<Rc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

impl<'a, L: ?Sized> HitTestResult<'a, L> {
    // Source: hit_test_result.cc:131-136
    pub fn Assign(&mut self, other: &Self) {
        self.hit_test_request_ = other.hit_test_request_.clone();
        self.PopulateFromCachedResult(other);
    }
    // Source: hit_test_result.cc:138-148
    pub fn EqualForCacheability(&self, other: &Self) -> bool {
        self.hit_test_request_
            .EqualForCacheability(&other.hit_test_request_)
            && self.inner_node_ == other.inner_node_
            && self.inner_element_ == other.inner_element_
            && self.inner_possibly_pseudo_node_ == other.inner_possibly_pseudo_node_
            && self.point_in_inner_node_frame_ == other.point_in_inner_node_frame_
            && self.local_point_ == other.local_point_
            && self.inner_url_element_ == other.inner_url_element_
            && SameOwner(&self.scrollbar_, &other.scrollbar_)
            && self.is_over_embedded_content_view_ == other.is_over_embedded_content_view_
    }
    // Source: hit_test_result.cc:150-153
    pub fn CacheValues(&mut self, other: &HitTestResult<'_, L>) {
        self.hit_test_request_ = HitTestRequest::new(
            other.hit_test_request_.GetType() & !HitTestRequest::<L, dom::Node>::kAvoidCache,
            None,
        );
    }
    /// Assign the source cache entry after its CacheValues projection has
    /// removed request-scoped stop/callback borrows.
    pub fn AssignCachedValues(&mut self, other: &HitTestResult<'static, L>)
    where
        L: 'static,
    {
        self.CacheValues(other);
        self.PopulateFromCachedResult(other);
    }
    /// CacheValues removes the borrowed stop node and callback in Chromium.
    /// Retain only the canonical result owners so a LayoutView cache outlives
    /// an individual request without extending any Layout borrow.
    pub fn OwnedCachedValues(&self) -> HitTestResult<'static, L>
    where
        L: 'static,
    {
        let mut cached = HitTestResult::default();
        cached.PopulateFromCachedResult(self);
        cached.CacheValues(self);
        cached
    }
    // Source: hit_test_result.cc:155-174
    pub fn PopulateFromCachedResult(&mut self, other: &HitTestResult<'_, L>) {
        self.document_ = other.document_.clone();
        self.inner_node_ = other.inner_node_;
        self.inner_element_ = other.inner_element_;
        self.inner_possibly_pseudo_node_ = other.inner_possibly_pseudo_node_;
        self.inner_layout_object_ = other.inner_layout_object_.clone();
        self.point_in_inner_node_frame_ = other.point_in_inner_node_frame_;
        self.local_point_ = other.local_point_;
        self.inner_url_element_ = other.inner_url_element_;
        self.scrollbar_ = other.scrollbar_.clone();
        self.is_over_embedded_content_view_ = other.is_over_embedded_content_view_;
        self.cacheable_ = other.cacheable_;
        self.is_over_resizer_ = other.is_over_resizer_;
        self.is_over_scroll_corner_ = other.is_over_scroll_corner_;
        *self.list_based_test_result_.get_mut() = other.list_based_test_result_.borrow().clone();
    }
    // Source: hit_test_result.h:87-90,92,103-128,145,151-162,182-183,202-204
    pub fn InnerNode(&self) -> Option<&dom::Node> {
        self.inner_node_.as_ref()
    }
    pub fn InnerPossiblyPseudoNode(&self) -> Option<&dom::Node> {
        self.inner_possibly_pseudo_node_.as_ref()
    }
    pub fn InnerElement(&self) -> Option<&dom::Element> {
        self.inner_element_.as_ref()
    }
    pub fn URLElement(&self) -> Option<&dom::Element> {
        self.inner_url_element_.as_ref()
    }
    /// inner_node_->GetDocument(), with its frame: the owner the result's
    /// nodes are read through.
    pub fn InnerNodeDocument(&self) -> Option<&Rc<NodeContext>> {
        self.document_.as_ref()
    }
    /// The LayoutObject InnerPossiblyPseudoNode was hit through.
    pub fn InnerLayoutObject(&self) -> Option<&LayoutObjectOwner> {
        self.inner_layout_object_.as_ref()
    }
    /// The hit InnerPossiblyPseudoNode was set from, to set it again.
    pub fn InnerPossiblyPseudoHit(&self) -> Option<HitTestNode> {
        Some(HitTestNode {
            node: self.inner_possibly_pseudo_node_?,
            layout_object: self.inner_layout_object_.clone(),
            document: self.document_.clone()?,
        })
    }
    /// Node::GetLayoutObject() for a node of this result. A mouse press
    /// can rebuild the layout tree before selection or UA shadow retargeting.
    /// Resolve the live slot even for the original node. A Persistent keeps
    /// the old box allocated after Destroy(), including its former ancestors.
    /// InnerLayoutObject separately identifies the box hit during traversal.
    pub fn LayoutObjectFor(&self, node: dom::Node) -> Option<LayoutObjectOwner> {
        self.document_.as_ref()?.LayoutObjectFor(node, None)
    }
    /// A node of this result's Document as a hit, with its LayoutObject.
    pub fn HitFor(&self, node: dom::Node) -> Option<HitTestNode> {
        let document = self.document_.as_ref()?;
        Some(HitTestNode {
            node,
            layout_object: self.LayoutObjectFor(node),
            document: document.clone(),
        })
    }
    pub fn GetScrollbar(&self) -> Option<&ScrollbarRef> {
        self.scrollbar_.as_ref()
    }
    pub fn IsOverEmbeddedContentView(&self) -> bool {
        self.is_over_embedded_content_view_
    }
    pub fn PointInInnerNodeFrame(&self) -> &PhysicalOffset {
        &self.point_in_inner_node_frame_
    }
    pub fn SetPointInInnerNodeFrame(&mut self, point: PhysicalOffset) {
        self.point_in_inner_node_frame_ = point;
    }
    pub fn RoundedPointInInnerNodeFrame(&self) -> gfx::Point {
        foundation::ToRoundedPoint(&self.point_in_inner_node_frame_)
    }
    pub fn LocalPoint(&self) -> &PhysicalOffset {
        &self.local_point_
    }
    pub fn SetNodeAndPosition(&mut self, node: Option<HitTestNode>, point: PhysicalOffset) {
        self.local_point_ = point;
        self.SetInnerNode(node);
    }
    pub fn GetHitTestRequest(&self) -> &HitTestResultRequest<'a, L> {
        &self.hit_test_request_
    }
    pub fn SetIsOverEmbeddedContentView(&mut self, value: bool) {
        self.is_over_embedded_content_view_ = value;
    }
    pub fn SetIsOverResizer(&mut self, value: bool) {
        self.is_over_resizer_ = value;
    }
    pub fn IsOverResizer(&self) -> bool {
        self.is_over_resizer_
    }
    pub fn SetIsOverScrollCorner(&mut self, value: bool) {
        self.is_over_scroll_corner_ = value;
    }
    pub fn IsOverScrollCorner(&self) -> bool {
        self.is_over_scroll_corner_
    }
    pub fn IsCacheable(&self) -> bool {
        self.cacheable_
    }
    pub fn SetCacheable(&mut self, value: bool) {
        self.cacheable_ = value;
    }
    pub fn HasListBasedResult(&self) -> bool {
        self.GetHitTestRequest().ListBased() && self.InnerNode().is_some()
    }

    // Source: hit_test_result.cc:186-195
    pub fn SetNodeAndFragmentPosition(
        &mut self,
        node: Option<HitTestNode>,
        fragment: Option<&::layout::result::PhysicalBoxFragment>,
        position: PhysicalOffset,
    ) {
        self.local_point_ = fragment.map_or(position, |fragment| {
            position + fragment.OffsetFromOwnerLayoutBox()
        });
        self.SetInnerNode(node);
    }
    // Source: hit_test_result.cc:197-201
    pub fn OverrideNodeAndPosition(&mut self, node: Option<HitTestNode>, position: PhysicalOffset) {
        self.local_point_ = position;
        self.SetInnerNode(node);
    }
    // Source: hit_test_result.cc:203-251
    pub fn GetPosition(&self) -> PositionWithAffinity {
        let node = self.inner_possibly_pseudo_node_?;
        let document = self.document_.as_ref()?;
        let layout = document.Layout(self.inner_layout_object_.as_ref());
        debug_assert!(layout.is_none_or(|layout| layout.IsPrePaintClean()));
        let layout = layout?;
        assert!(!layout.LockedAncestorPreventingPaint());
        if layout.ChildPaintBlockedByDisplayLock() {
            return document.CaretPosition(node, CaretPositionQuery::NodeOffsetZeroDefaultAffinity);
        }
        if let Some(pseudo) = document.Pseudo(node) {
            match pseudo.Kind() {
                PseudoKind::Before | PseudoKind::Marker => {
                    return document.CaretPosition(
                        pseudo.UltimateOriginatingElement(),
                        CaretPositionQuery::FirstMostForward,
                    );
                }
                PseudoKind::After => {
                    return document.CaretPosition(
                        pseudo.UltimateOriginatingElement(),
                        CaretPositionQuery::LastMostBackward,
                    );
                }
                PseudoKind::CheckMark => {
                    return document.CaretPosition(
                        self.inner_node_.expect("a pseudo has an originating node"),
                        CaretPositionQuery::FirstMostForward,
                    );
                }
                PseudoKind::Other => {}
            }
        }
        layout.PositionForPoint(node, self.LocalPoint())
    }
    // Source: hit_test_result.cc:253-280
    pub fn GetPositionForInnerNodeOrImageMapImage(&self) -> PositionWithAffinity {
        let document = self.document_.as_ref()?;
        let mut node = self.inner_possibly_pseudo_node_;
        if node.is_some_and(|node| document.Pseudo(node).is_none()) {
            node = self.InnerNodeOrImageMapImage();
        }
        let node = node?;
        let owner = self.LayoutObjectFor(node);
        let layout = document.Layout(owner.as_ref());
        debug_assert!(layout.is_none_or(|layout| layout.IsPrePaintClean()));
        let layout = layout?;
        assert!(!layout.LockedAncestorPreventingPaint());
        if layout.ChildPaintBlockedByDisplayLock() {
            return document.CaretPosition(node, CaretPositionQuery::NodeOffsetZeroDefaultAffinity);
        }
        let position = layout.PositionForPoint(node, self.LocalPoint());
        if position.is_none() {
            return document.CaretPosition(node, CaretPositionQuery::FirstInOrBefore);
        }
        position
    }
    // Source: hit_test_result.cc:282-302
    pub fn SetToShadowHostIfInUAShadowRoot(&mut self) {
        let Some(node) = self.inner_node_ else {
            return;
        };
        let Some(document) = self.document_.clone() else {
            return;
        };
        let mut root = document.ContainingShadowRoot(node);
        let mut shadow_host = None;
        while let Some(containing_root) = root.filter(|root| root.IsUserAgent()) {
            let host = containing_root.Host();
            root = document.ContainingShadowRoot(host);
            shadow_host = Some(host);
            let owner_host = document
                .OwnerShadowHost(node)
                .and_then(|host| self.HitFor(host));
            self.OverrideNodeAndPosition(owner_host, self.local_point_);
        }
        if let Some(host) = shadow_host {
            let host = self.HitFor(host);
            self.OverrideNodeAndPosition(host, self.local_point_);
        }
    }
    // Source: hit_test_result.cc:304-314
    pub fn GetScrollableContainer(&self) -> CompositorElementId {
        let (Some(node), Some(document)) = (self.inner_node_, self.document_.as_ref()) else {
            return CompositorElementId::default();
        };
        let owner = self.LayoutObjectFor(node);
        document
            .Layout(owner.as_ref())
            .and_then(|layout| layout.ScrollableAreaIds().next())
            .unwrap_or_default()
    }
    // Source: hit_test_result.cc:316-333
    pub fn ImageAreaForImage(&self) -> Option<HitTestNode> {
        let inner = self
            .inner_node_
            .expect("ImageAreaForImage requires an inner node");
        let document = self.document_.as_ref()?;
        let is_image = |node: dom::Node| {
            document
                .Element(node)
                .is_some_and(|element| document.Kind(element) == ElementKind::Image)
        };
        let mut image = is_image(inner).then_some(inner);
        if image.is_none() && document.IsInShadowTree(inner) {
            if document
                .ContainingShadowRoot(inner)
                .is_some_and(|root| root.IsUserAgent())
            {
                image = document.OwnerShadowHost(inner).filter(|host| is_image(*host));
            }
        }
        let image = image?;
        let image_layout = self.LayoutObjectFor(image);
        let layout = document
            .Layout(image_layout.as_ref())
            .filter(|layout| layout.IsBox())?;
        let map = document.ImageMap(document.Element(image)?)?;
        let area = document.AreaForPoint(&map, self.LocalPoint(), layout)?;
        Some(HitTestNode::ForNode(document, area, image_layout.as_ref()))
    }
    // Source: hit_test_result.cc:335-362
    pub fn SetInnerNode(&mut self, node: Option<HitTestNode>) {
        let Some(hit) = node else {
            self.inner_possibly_pseudo_node_ = None;
            self.inner_layout_object_ = None;
            self.inner_node_ = None;
            self.inner_element_ = None;
            return;
        };
        let document = hit.document;
        let mut node = hit.node;
        self.document_ = Some(document.clone());
        self.inner_possibly_pseudo_node_ = Some(node);
        self.inner_layout_object_ = hit.layout_object;
        if let Some(pseudo) = document.Pseudo(node) {
            node = pseudo.InnerNodeForHitTesting();
        }
        self.inner_node_ = Some(node);
        if let Some(area) = self.ImageAreaForImage() {
            self.inner_node_ = Some(area.node);
            self.inner_possibly_pseudo_node_ = Some(area.node);
            self.inner_layout_object_ = area.layout_object;
        }
        let node = self.inner_node_.unwrap();
        self.inner_element_ = document
            .Element(node)
            .or_else(|| document.FlatTreeParentElement(node));
    }
    // Source: hit_test_result.cc:364-371
    pub fn InnerPossiblyPseudoElement(&self) -> Option<dom::Node> {
        if let (Some(node), Some(document)) =
            (self.inner_possibly_pseudo_node_, self.document_.as_ref())
        {
            if document
                .Pseudo(node)
                .is_some_and(|pseudo| pseudo.SupportsHitTesting())
            {
                return Some(node);
            }
        }
        self.inner_element_.map(dom::Node::from)
    }
    // Source: hit_test_result.cc:373-379
    pub fn SetURLElement(&mut self, element: Option<dom::Element>) {
        self.inner_url_element_ = element;
    }
    pub fn SetScrollbar(&mut self, scrollbar: Option<ScrollbarRef>) {
        self.scrollbar_ = scrollbar;
    }
    // Source: hit_test_result.cc:381-385
    pub fn InnerNodeFrame(&self) -> Option<FrameRef> {
        self.inner_node_?;
        self.document_.as_ref()?.Frame()
    }
    // Source: hit_test_result.cc:387-394
    pub fn IsSelected(&self, location: &HitTestLocation) -> bool {
        self.InnerNodeFrame()
            .is_some_and(|frame| frame.SelectionContains(location.Point()))
    }
    // Source: hit_test_result.cc:396-421
    pub fn Title(&self, direction: &mut TextDirection) -> Option<String> {
        *direction = TextDirection::kLtr;
        let document = self.document_.as_ref()?;
        let mut title_node = self.inner_node_;
        while let Some(node) = title_node {
            if let Some(element) = document.Element(node) {
                if document.Kind(element).IsHtml() {
                    let layout = self.LayoutObjectFor(node);
                    if let Some((title, title_direction)) =
                        document.DirectionalTitle(element, layout.as_ref())
                    {
                        *direction = title_direction;
                        return Some(title);
                    }
                } else if let Some(title) = document.Title(element) {
                    let layout = self.LayoutObjectFor(node);
                    if let Some(layout) = document.Layout(layout.as_ref()) {
                        *direction = layout.Direction();
                    }
                    return Some(title);
                }
            }
            title_node = document.FlatTreeParent(node);
        }
        None
    }
    // Source: hit_test_result.cc:423-435
    pub fn AltDisplayString(&self) -> Option<String> {
        let document = self.document_.as_ref()?;
        let node = self.InnerNodeOrImageMapImage()?;
        let element = document.Element(node)?;
        let kind = document.Kind(element);
        if kind == ElementKind::Image || kind.IsInput() {
            return document.Alt(element);
        }
        None
    }
    // Source: hit_test_result.cc:437-448
    pub fn GetImage(&self) -> Option<ImageRef> {
        self.LoadedImage().map(|(image, _)| image)
    }
    fn LoadedImage(&self) -> Option<(ImageRef, LayoutObjectOwner)> {
        let document = self.document_.as_ref()?;
        let node = self.InnerNodeOrImageMapImage()?;
        let owner = self.LayoutObjectFor(node)?;
        let content = Self::GetImageContent(document.Layout(Some(&owner))?)?;
        if content.ErrorOccurred() || !content.HasImage() {
            return None;
        }
        Some((content.GetImage()?, owner))
    }
    // Source: hit_test_result.cc:450-457
    pub fn ImageRect(&self) -> gfx::Rect {
        let Some((_, owner)) = self.LoadedImage() else {
            return gfx::Rect::default();
        };
        gfx::ToEnclosingRect(
            self.document_
                .as_ref()
                .and_then(|document| document.Layout(Some(&owner)))
                .expect("a loaded image has layout")
                .AbsoluteContentQuad()
                .BoundingBox(),
        )
    }
    // Source: hit_test_result.cc:459-478
    pub fn AbsoluteImageURL(&self) -> Url {
        let document = self.document_.as_ref()?;
        let node = self.InnerNodeOrImageMapImage()?;
        let owner = self.LayoutObjectFor(node);
        let layout = document.Layout(owner.as_ref());
        if !HasImageSourceURL(document, node, layout) {
            return None;
        }
        if let Some(content) = layout.and_then(Self::GetImageContent) {
            if content.IsAutomaticUpgrade() {
                return content.Url();
            }
        }
        let value = document.ImageSourceURL(
            document
                .Element(node)
                .expect("an image source belongs to an element"),
        );
        if value.is_empty() {
            return None;
        }
        document.CompleteURL(
            value.trim_matches(|c| {
                matches!(c, '\u{0009}' | '\u{000a}' | '\u{000c}' | '\u{000d}' | ' ')
            }),
        )
    }
    // Source: hit_test_result.cc:480-484
    pub fn AbsoluteMediaURL(&self) -> Url {
        self.MediaElement()?.CurrentSrc()
    }
    // Source: hit_test_result.cc:486-508
    pub fn GetMediaStreamDescriptor(
        &self,
    ) -> Option<Rc<dyn dom::persistent_document::DOMMediaStreamDescriptor>> {
        match self.MediaElement()?.SrcObject() {
            MediaSrcObject::Stream(stream) => stream,
            _ => None,
        }
    }
    pub fn GetMediaSourceHandle(
        &self,
    ) -> Option<Rc<dyn dom::persistent_document::DOMMediaSourceHandle>> {
        match self.MediaElement()?.SrcObject() {
            MediaSrcObject::Source(source) => source,
            _ => None,
        }
    }
    // Source: hit_test_result.cc:510-519
    fn MediaElement(&self) -> Option<Rc<HTMLMediaElement>> {
        let node = self.inner_node_?;
        let document = self.document_.as_ref()?;
        let owner = self.LayoutObjectFor(node);
        if !document
            .Layout(owner.as_ref())
            .is_some_and(|layout| layout.IsMedia())
        {
            return None;
        }
        document.Media(document.Element(node)?)
    }
    // Source: hit_test_result.cc:521-539
    pub fn AbsoluteLinkURL(&self) -> Url {
        self.document_.as_ref()?.HrefURL(self.inner_url_element_?)
    }
    pub fn IsLiveLink(&self) -> bool {
        self.inner_url_element_
            .zip(self.document_.as_ref())
            .is_some_and(|(element, document)| document.IsLiveLink(element))
    }
    pub fn IsOverLink(&self) -> bool {
        self.inner_url_element_
            .zip(self.document_.as_ref())
            .is_some_and(|(element, document)| document.IsLink(element))
    }
    pub fn TextContent(&self) -> String {
        self.inner_url_element_
            .zip(self.document_.as_ref())
            .map_or_else(String::new, |(element, document)| {
                document.TextContent(element)
            })
    }
    // Source: hit_test_result.cc:541-557
    pub fn IsContentEditable(&self) -> bool {
        let (Some(node), Some(document)) = (self.inner_node_, self.document_.as_ref()) else {
            return false;
        };
        if let Some(element) = document.Element(node) {
            let kind = document.Kind(element);
            if kind == ElementKind::TextArea {
                return !document.IsDisabledOrReadOnly(element);
            }
            if kind.IsInput() {
                return !document.IsDisabledOrReadOnly(element) && document.IsTextField(element);
            }
        }
        document.IsEditable(node)
    }
    // Source: hit_test_result.cc:559-583
    fn AddNodeToListBasedTestResultInternal(
        &mut self,
        node: Option<HitTestNode>,
        _location: &HitTestLocation,
    ) -> (bool, ListBasedHitTestBehavior) {
        use ListBasedHitTestBehavior::*;
        if !self.GetHitTestRequest().ListBased() {
            return (false, kStopHitTesting);
        }
        let Some(hit) = node else {
            return (false, kContinueHitTesting);
        };
        let (node, document) = (hit.node, hit.document.clone());
        self.MutableListBasedTestResult().insert(hit);
        if self.GetHitTestRequest().PenetratingList() {
            let mut behavior = kContinueHitTesting;
            if self.GetHitTestRequest().UseHitNodeCb() {
                let _invalidation_disallowed = document.DisallowInvalidation();
                behavior = self.GetHitTestRequest().RunHitNodeCb(&node);
            }
            return (false, behavior);
        }
        (true, kContinueHitTesting)
    }
    // Source: hit_test_result.cc:585-602
    fn GetImageContent(layout: LayoutObjectRef<'_>) -> Option<ImageContentRef> {
        if layout.IsImage() || layout.IsSVGImage() {
            return layout.ImageContent();
        }
        None
    }
    // Source: hit_test_result.cc:604-616
    pub fn AddNodeToListBasedTestResult(
        &mut self,
        node: Option<HitTestNode>,
        location: &HitTestLocation,
        rect: &PhysicalRect,
    ) -> ListBasedHitTestBehavior {
        let (check_containment, behavior) =
            self.AddNodeToListBasedTestResultInternal(node, location);
        if !check_containment {
            return behavior;
        }
        if rect.Contains(location.BoundingBox()) {
            ListBasedHitTestBehavior::kStopHitTesting
        } else {
            ListBasedHitTestBehavior::kContinueHitTesting
        }
    }
    // Source: hit_test_result.cc:618-631
    pub fn AddNodeToListBasedTestResultQuad(
        &mut self,
        node: Option<HitTestNode>,
        location: &HitTestLocation,
        quad: &gfx::QuadF,
    ) -> ListBasedHitTestBehavior {
        let (check_containment, behavior) =
            self.AddNodeToListBasedTestResultInternal(node, location);
        if !check_containment {
            return behavior;
        }
        if quad.ContainsQuad(&gfx::QuadF::from(gfx::RectF::from(*location.BoundingBox()))) {
            ListBasedHitTestBehavior::kStopHitTesting
        } else {
            ListBasedHitTestBehavior::kContinueHitTesting
        }
    }
    // Source: hit_test_result.cc:633-645
    pub fn AddNodeToListBasedTestResultRegion(
        &mut self,
        node: Option<HitTestNode>,
        location: &HitTestLocation,
        region: &HitTestRegion,
    ) -> ListBasedHitTestBehavior {
        let (check_containment, behavior) =
            self.AddNodeToListBasedTestResultInternal(node, location);
        if !check_containment {
            return behavior;
        }
        if region.Contains(&location.ToEnclosingRect()) {
            ListBasedHitTestBehavior::kStopHitTesting
        } else {
            ListBasedHitTestBehavior::kContinueHitTesting
        }
    }
    // Source: hit_test_result.cc:647-673
    pub fn Append(&mut self, other: &Self) {
        debug_assert!(self.GetHitTestRequest().ListBased());
        if self.scrollbar_.is_none() && other.scrollbar_.is_some() {
            self.SetScrollbar(other.scrollbar_.clone());
        }
        if self.inner_node_.is_none() && other.inner_node_.is_some() {
            self.document_ = other.document_.clone();
            self.inner_node_ = other.inner_node_;
            self.inner_element_ = other.inner_element_;
            self.inner_possibly_pseudo_node_ = other.inner_possibly_pseudo_node_;
            self.inner_layout_object_ = other.inner_layout_object_.clone();
            self.local_point_ = other.local_point_;
            self.point_in_inner_node_frame_ = other.point_in_inner_node_frame_;
            self.inner_url_element_ = other.inner_url_element_;
            self.is_over_embedded_content_view_ = other.is_over_embedded_content_view_;
            self.is_over_resizer_ = other.is_over_resizer_;
            self.is_over_scroll_corner_ = other.is_over_scroll_corner_;
        }
        if let Some(nodes) = other.list_based_test_result_.borrow().as_ref() {
            let set = self.MutableListBasedTestResult();
            for hit in nodes.entries.iter() {
                set.insert(hit.clone());
            }
        }
    }
    // Source: hit_test_result.cc:675-685
    pub fn ListBasedTestResult(&self) -> Ref<'_, NodeSet> {
        if self.list_based_test_result_.borrow().is_none() {
            *self.list_based_test_result_.borrow_mut() = Some(NodeSet::default());
        }
        Ref::map(self.list_based_test_result_.borrow(), |set| {
            set.as_ref().unwrap()
        })
    }
    fn MutableListBasedTestResult(&mut self) -> &mut NodeSet {
        self.list_based_test_result_
            .get_mut()
            .get_or_insert_with(NodeSet::default)
    }
    // Source: hit_test_result.cc:687-703. The resolved node is one of the
    // list-based nodes; it updates the result through the LayoutObject it
    // was hit through (resolved_node->GetLayoutObject()->UpdateHitTestResult).
    pub fn ResolveRectBasedTest(
        &mut self,
        resolved_node: dom::Node,
        resolved_point_in_main_frame: PhysicalOffset,
    ) -> HitTestLocation {
        let listed = self
            .list_based_test_result_
            .borrow()
            .as_ref()
            .and_then(|set| set.Hit(resolved_node).cloned());
        let hit = listed.or_else(|| self.HitFor(resolved_node));
        self.point_in_inner_node_frame_ = resolved_point_in_main_frame;
        self.SetInnerNode(None);
        *self.list_based_test_result_.get_mut() = None;
        if let Some(hit) = hit {
            let updates = hit
                .document
                .Layout(hit.layout_object.as_ref())
                .is_some_and(|layout| layout.HasNodeForHitTest());
            if updates {
                self.SetNodeAndPosition(Some(hit), PhysicalOffset::default());
            }
        }
        HitTestLocation::FromPhysicalOffset(resolved_point_in_main_frame)
    }
    // Source: hit_test_result.cc:705-719
    pub fn InnerNodeOrImageMapImage(&self) -> Option<dom::Node> {
        let node = self.inner_node_?;
        let Some(document) = self.document_.as_ref() else {
            return Some(node);
        };
        if let Some(element) = document.Element(node) {
            if matches!(document.Kind(element), ElementKind::Area | ElementKind::Map) {
                if let Some(image) = document.ImageElement(element) {
                    return Some(image);
                }
            }
        }
        Some(node)
    }
}
