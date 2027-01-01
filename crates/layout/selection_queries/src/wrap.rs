//! TextControlElement::ValueWithHardLineBreaks, cc:82-129,1215-1251.
//! Native InlineCursor/OffsetMapping and Node/Text owners remain in Layout;
//! only the final lossless value crosses its boundary.
use crate::LayoutSelectionEngine;
use layout_base::inline_cursor::InlineCursor;
use layout_base::internal::layout_input::LiveNode;
use layout_base::{
    internal::layout_object_builder::LayoutObjectTree,
    internal::{
        algorithm_forward::OffsetMapping, editing::forward::Position, inline_node::InlineNode,
        layout_block_flow::LayoutBlockFlow, layout_object::LayoutObjectFromNode,
    },
};
use std::rc::Rc;
fn GetNextSoftBreak(mapping: &OffsetMapping, cursor: &mut InlineCursor) -> Position {
    while cursor.IsNotNull() {
        debug_assert!(cursor.Current().IsLineBox());
        let token = cursor.Current().GetInlineBreakToken();
        cursor.MoveToNextLine();
        if cursor.IsNull() {
            return Position::default();
        }
        if let Some(token) = unsafe { token.as_ref() }.filter(|t| !t.IsForcedBreak()) {
            return mapping.GetFirstPosition(token.StartTextOffset());
        }
    }
    Position::default()
}
fn AppendWrappedNode(
    node: LiveNode<'_>,
    mapping: &OffsetMapping,
    cursor: &mut InlineCursor,
    break_position: &mut Position,
    result: &mut Vec<u16>,
) {
    let object = unsafe { &*LayoutObjectFromNode(node) };
    if object.IsBR() {
        // TextControlElement::PlaceholderElement() != node.
        let placeholder = node
            .OwnerShadowHost()
            .and_then(|host| host.TextControlPlaceholderElement());
        if placeholder != Some(node) {
            result.push(10);
        }
    } else if node.IsTextNode() {
        // CharacterData::data (character_data.h).
        let data = node.DataUTF16();
        let mut position = 0;
        while break_position.node_id == Some(node.Id()) && break_position.offset <= data.len() {
            let offset = break_position.offset;
            if offset > position {
                result.extend_from_slice(&data[position..offset]);
                position = offset;
                result.push(10);
            }
            *break_position = GetNextSoftBreak(mapping, cursor);
        }
        result.extend_from_slice(&data[position..]);
    }
    while break_position.node_id == Some(node.Id()) {
        *break_position = GetNextSoftBreak(mapping, cursor);
    }
}
impl LayoutSelectionEngine {
    /// None is the source's no LayoutObject/no valid IFC branch; the control
    /// then returns its own unchanged Value(), as cc:1220-1225,1251 specifies.
    pub(crate) fn HardWrappedValue(
        &self,
        tree: &LayoutObjectTree,
        inner_editor: u64,
    ) -> Option<Rc<[u16]>> {
        let object = tree.GetLayoutObjectForNode(inner_editor)?;
        assert!(object.IsLayoutBlockFlow());
        let mut anonymous = object.SlowFirstChild();
        let mut result = Vec::new();
        let mut valid = false;
        while let Some(flow_object) = unsafe { anonymous.as_ref() } {
            assert!(flow_object.IsLayoutBlockFlow());
            let flow = unsafe { &*(anonymous as *const LayoutBlockFlow) };
            let mut cursor = InlineCursor::from_container(flow);
            if cursor.IsNotNull() {
                if let Some(mapping) =
                    unsafe { InlineNode::GetOffsetMapping(anonymous.cast()).as_ref() }
                {
                    valid = true;
                    let mut break_position = GetNextSoftBreak(mapping, &mut cursor);
                    let mut node = unsafe { flow_object.SlowFirstChild().as_ref() }
                        .and_then(|first| first.GetNode());
                    while let Some(current) = node {
                        let Some(layout) = (unsafe { LayoutObjectFromNode(current).as_ref() })
                        else {
                            break;
                        };
                        if layout.Parent() != anonymous {
                            break;
                        }
                        AppendWrappedNode(
                            current,
                            mapping,
                            &mut cursor,
                            &mut break_position,
                            &mut result,
                        );
                        node = current.nextSibling();
                    }
                }
            }
            anonymous = flow_object.NextSibling();
        }
        valid.then(|| result.into())
    }
}
