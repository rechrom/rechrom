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
