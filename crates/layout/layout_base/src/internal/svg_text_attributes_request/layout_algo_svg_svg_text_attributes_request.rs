use super::super::inline_item::InlineItems;
use super::super::inline_node::InlineNode;
use super::super::svg_inline_node_data::SvgInlineNodeData;
use foundation::{String, Vector};

// cpp: layoutng/internal/svg_text_attributes_request.h:12-17
pub struct SvgTextAttributesBuildRequest<'a> {
    pub node: &'a InlineNode,
    pub text: &'a String,
    pub items: &'a InlineItems,
    pub include_ifc_offsets: bool,
}

impl<'a> SvgTextAttributesBuildRequest<'a> {
    pub fn new(node: &'a InlineNode, text: &'a String, items: &'a InlineItems) -> Self {
        Self {
            node,
            text,
            items,
            include_ifc_offsets: false,
        }
    }
}

/// Move the resolved attributes into the collecting InlineNode's heap.
/// Offsets are temporary and only used to map anchored chunks to DOM text.
#[derive(Default)]
pub struct SvgTextAttributesBuildResult {
    pub data: SvgInlineNodeData,
    pub ifc_text_content_offsets: Vector<u32>,
}
