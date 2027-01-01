//! The typed Layout side of the DOM node's layout slots: Node::layout_object_
//! and the two ElementRareDataVector members whose types live in
//! core/layout and core/css (dom_node stores them opaquely).
//!
//! Source: third_party/blink/renderer/core/dom/node.h (GetLayoutObject),
//! core/dom/element_rare_data_vector.h (GetOutOfFlowData / SetOutOfFlowData,
//! GetAnchorPositionScrollData / SetAnchorPositionScrollData), element.cc
//! (Element::GetAnchorPositionScrollData, Element::GetOutOfFlowData,
//! Element::RemoveAnchorPositionScrollData) at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.

use dom_node::LiveNode;

use super::LayoutObject;
use crate::internal::anchor_position_scroll_data::AnchorPositionScrollData;
use crate::internal::css::out_of_flow_data::OutOfFlowData;

/// Node::GetLayoutObject (node.h): the LayoutObject the LayoutTreeBuilder
/// attached for `node`, or null.
///
/// The DOM slot is an untraced edge (as Blink's is). A destroy that ran
/// without a Document lease cannot clear it, so a pointer is accepted only
/// while it is still a managed layout object whose `node_` is this node.
pub fn LayoutObjectFromNode(node: LiveNode<'_>) -> *mut LayoutObject {
    let object = node.LayoutObjectSlot().Get().cast::<LayoutObject>();
    if object.is_null() || !foundation::IsManagedLayoutAddress(object) {
        return std::ptr::null_mut();
    }
    if unsafe { &*object }.node_ != Some(node.Handle()) {
        return std::ptr::null_mut();
    }
    object
}

/// HitTestResult reads a live DOM slot after a listener may have replaced
/// the box (hit_test_result.cc:203-280). Pin only the current object for
/// the duration of the read. Never root a LayoutObject in a cached hit.
pub fn HitTestLayoutObject(node: LiveNode<'_>) -> Option<foundation::Persistent<LayoutObject>> {
    let object = LayoutObjectFromNode(node);
    let current = unsafe { object.as_ref() }?;
    (!current.WasDestroyedForTreeUpdate()).then(|| foundation::Persistent::from_ptr(object))
}

/// `node->GetLayoutObject()` over a node handle held in a core/layout
/// container (Blink's `Member<Element>`): resolved through the leased
/// Document, null outside a lease or when the node has no LayoutObject.
pub fn LayoutObjectForNode(node: dom_node::Node) -> *mut LayoutObject {
    crate::layout_engine::document_lease::LeasedNode(node)
        .map_or(std::ptr::null_mut(), LayoutObjectFromNode)
}

/// Element::ImplicitAnchorElement (element.cc): for an HTMLElement, its
/// HTMLElement::implicitAnchor(), the invoker the PopoverData recorded when
/// the popover was shown (html_element.cc ShowPopoverInternal ->
/// SetImplicitAnchor). None for any other node.
pub fn ImplicitAnchorElement(element: LiveNode<'_>) -> Option<dom_node::Node> {
    if !element.IsAnyHTMLElement() {
        return None;
    }
    let document = element.GetDocument();
    let anchor_id = document
        .PopupLifecycleState()
        .popovers
        .get(&element.Id())?
        .implicit_anchor?;
    let index = document.FindNodeById(anchor_id)?;
    Some(document.NodeHandle(index))
}

/// Element::GetOutOfFlowData (element.cc).
pub fn GetOutOfFlowData(element: LiveNode<'_>) -> *mut OutOfFlowData {
    element
        .GetElementRareData()
        .map_or(std::ptr::null_mut(), |data| {
            data.OutOfFlowDataSlot().Get().cast::<OutOfFlowData>()
        })
}

/// ElementRareDataVector::SetOutOfFlowData; `data` is a managed object or
/// null.
pub fn SetOutOfFlowData(element: LiveNode<'_>, data: *mut OutOfFlowData) {
    element
        .EnsureElementRareData()
        .OutOfFlowDataSlot()
        .Set(data.cast::<()>());
}

/// Element::GetAnchorPositionScrollData (element.cc).
pub fn GetAnchorPositionScrollData(element: LiveNode<'_>) -> *mut AnchorPositionScrollData {
    element
        .GetElementRareData()
        .map_or(std::ptr::null_mut(), |data| {
            data.AnchorPositionScrollDataSlot()
                .Get()
                .cast::<AnchorPositionScrollData>()
        })
}

/// ElementRareDataVector::SetAnchorPositionScrollData; null removes it
/// (Element::RemoveAnchorPositionScrollData).
pub fn SetAnchorPositionScrollData(element: LiveNode<'_>, data: *mut AnchorPositionScrollData) {
    element
        .EnsureElementRareData()
        .AnchorPositionScrollDataSlot()
        .Set(data.cast::<()>());
}
