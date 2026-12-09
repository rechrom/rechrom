mod layout_mutations;
pub mod layout_object_tree_builder;
mod persistent_tree_builder;
#[cfg(test)]
pub use persistent_tree_builder::BuildLayoutObjectTree;
pub use persistent_tree_builder::AttachLayoutTree;
pub use layout_mutations::DOMLayoutMutations;

// The DOM-owned SVG shape geometry lives below Layout with
// the node tree; LayoutTreeBuilder reads it from there.
pub use dom_node::layout_mapping::{
    svg_mask_shape, svg_shape_data, SVGMaskShape,
    SVGShapeDataForResourceNode,
};
