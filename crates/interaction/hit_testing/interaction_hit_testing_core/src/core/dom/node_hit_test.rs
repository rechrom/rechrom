// Copyright 2026 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Source: third_party/blink/renderer/core/dom/node.cc:3018-3034
use crate::core::dom::node::NodeContext;
use crate::core::layout::hit_test_result::ElementKind;

pub fn EnclosingLinkEventParentOrSelf(
    document: &NodeContext,
    node: dom::Node,
) -> Option<dom::Element> {
    let mut current = Some(node);
    while let Some(node) = current {
        if let Some(element) = document.Element(node) {
            if document.IsLink(element) && document.Kind(element) != ElementKind::Image {
                return Some(element);
            }
        }
        current = document.FlatTreeParent(node);
    }
    None
}

/// Read-only Node::CanStartSelection facts. A caller encountering a locked
/// ancestor must prepare that source layout-tree update before retrying.
/// Source: node.cc:2038-2063.
// Kept: two real impls (SelectionStartNodeFacts here, interaction_editing's
// selection geometry node).
pub trait SelectionStartNode {
    /// Which override of the virtual Node::CanStartSelection the node's
    /// class runs (HTMLButtonElement, HTMLSelectElement, HTMLInputElement,
    /// HTMLAnchorElementBase, SVGAElement).
    fn CanStartSelectionOverride(&self) -> dom::persistent_document::CanStartSelectionOverride;
    fn LockedAncestorPreventingPaint(&self) -> bool;
    fn IsEditable(&self) -> bool;
    /// The node is an HTMLAnchorElementBase (<a>, <area>) whose IsLink() is
    /// set: html_anchor_element.cc:295-299 overrides CanStartSelection.
    fn IsLinkAnchorElement(&self) -> bool;
    fn LayoutSelectionStyle(&self) -> Option<(style_values::EUserSelect, style_values::EUserDrag)>;
    fn FlatTreeParentForSelection(&self) -> Option<Box<dyn SelectionStartNode + '_>>;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionStartNeedsLayoutTreeUpdate;
pub fn CanStartSelection(
    node: &dyn SelectionStartNode,
) -> Result<bool, SelectionStartNeedsLayoutTreeUpdate> {
    use dom::persistent_document::CanStartSelectionOverride as O;
    match node.CanStartSelectionOverride() {
        O::Never => return Ok(false),
        O::LinkEditable => return Ok(node.IsEditable()),
        O::Node => {}
    }
    if node.LockedAncestorPreventingPaint() {
        return Err(SelectionStartNeedsLayoutTreeUpdate);
    }
    Ok(CanStartSelectionAfterLayoutTreeUpdate(node))
}
/// The caller has completed Node::CanStartSelection's synchronous locked
/// ancestor style-tree barrier. This is also the continuation of the ordinary
/// entry above; selection policy remains in one source implementation.
pub fn CanStartSelectionAfterLayoutTreeUpdate(node: &dyn SelectionStartNode) -> bool {
    // The element overrides run first: Node::CanStartSelection's recursion
    // calls the parent's virtual CanStartSelection (node.cc:2038-2063), so a text
    // node inside a link or <button> ends at that element's override.
    use dom::persistent_document::CanStartSelectionOverride as O;
    match node.CanStartSelectionOverride() {
        O::Never => return false,
        O::LinkEditable => return node.IsEditable(),
        O::Node => {}
    }
    if node.IsEditable() {
        return true;
    }
    if let Some((user_select, user_drag)) = node.LayoutSelectionStyle() {
        if user_select == style_values::EUserSelect::kNone {
            return false;
        }
        if user_drag != style_values::EUserDrag::kElement
            && matches!(
                user_select,
                style_values::EUserSelect::kText | style_values::EUserSelect::kAll
            )
        {
            return true;
        }
    }
    node.FlatTreeParentForSelection()
        .is_none_or(|parent| CanStartSelectionAfterLayoutTreeUpdate(parent.as_ref()))
}
