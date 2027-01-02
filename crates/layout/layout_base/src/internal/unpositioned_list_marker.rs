//! Shared pending marker and dispatch to the list item's document service.
#![allow(non_snake_case)]

use crate::{
    block_break_token::BlockBreakToken,
    box_fragment_builder::BoxFragmentBuilder,
    internal::{
        block_node::BlockNode,
        constraint_space::{BaselineAlgorithmType, ConstraintSpace},
        layout_box::LayoutBox,
        layout_object_factory_set::OutsideMarkerPlacement,
    },
    layout_result::LayoutResult,
    physical_fragment::PhysicalFragment,
};
use foundation::{LayoutUnit, Member, Visitor};
use layout_style::style::computed_style::ComputedStyle;

// cpp: layoutng/internal/unpositioned_list_marker.h:50-51,102-109
// The C++ class is stack-only. Rust callers construct it by value; its single
// traced member retains the original data layout and ownership boundary.
// The marker box supplies its document's list service. Block and Multicol
// decide when to ask for a baseline and when to accept the result.
#[repr(C)]
pub struct UnpositionedListMarker {
    marker_layout_object_: Member<LayoutBox>,
}

// The source's implicit copy constructor copies its single Member handle.
impl Clone for UnpositionedListMarker {
    fn clone(&self) -> Self {
        Self {
            marker_layout_object_: self.marker_layout_object_.clone(),
        }
    }
}

impl Default for UnpositionedListMarker {
    // cpp: layoutng/internal/unpositioned_list_marker.h:54
    fn default() -> Self {
        Self {
            marker_layout_object_: Member::from_ptr(std::ptr::null_mut()),
        }
    }
}

impl PartialEq for UnpositionedListMarker {
    // cpp: layoutng/internal/unpositioned_list_marker.h:88-90
    fn eq(&self, other: &Self) -> bool {
        self.marker_layout_object_.Get() == other.marker_layout_object_.Get()
    }
}

impl Eq for UnpositionedListMarker {}

#[allow(non_snake_case)]
impl UnpositionedListMarker {
    // Blink block_layout_algorithm.cc and column_layout_algorithm.cc:254-259.
    pub fn ForListItem(node: &BlockNode, incoming: Option<&BlockBreakToken>) -> Option<Self> {
        let marker = node.ListMarkerBlockNodeIfListItem();
        if !marker.is_non_null()
            || marker.ListMarkerOccupiesWholeLine()
            || incoming.is_some_and(|token| !token.HasUnpositionedListMarker())
        {
            return None;
        }
        Some(Self::FromBlockNode(&marker))
    }

    pub fn FromBlockNode(node: &BlockNode) -> Self {
        let marker = node.GetLayoutBox();
        debug_assert!(!marker.is_null() && unsafe { &*marker }.IsLayoutOutsideListMarker());
        Self::FromMarkerLayoutObject(marker)
    }

    pub fn Object(&self) -> &LayoutBox {
        unsafe { self.MarkerLayoutObject().as_ref() }.expect("expected an outside marker")
    }

    pub fn InlineOffset(&self, width: LayoutUnit) -> LayoutUnit {
        let marker = self.Object();
        marker.ListLayout().OutsideMarkerInlineOffset(marker, width)
    }

    // Blink list/unpositioned_list_marker.cc:39-53. The atomic inline
    // goes through its own node's installed algorithm for layout and sizing.
    pub fn Layout(&self, space: &ConstraintSpace, style: &ComputedStyle) -> &LayoutResult {
        let result = BlockNode::new(self.MarkerLayoutObject()).LayoutAtomicInline(
            space,
            style,
            space.UseFirstLineStyle(),
            BaselineAlgorithmType::kDefault,
        );
        unsafe { result.as_ref() }.expect("expected a list marker layout result")
    }

    pub fn ContentAlignmentBaseline(
        &self,
        space: &ConstraintSpace,
        content: &PhysicalFragment,
    ) -> Option<LayoutUnit> {
        self.Object()
            .ListLayout()
            .OutsideMarkerBaseline(space.GetWritingDirection(), content)
    }

    pub fn Position(
        &self,
        result: &LayoutResult,
        builder: &mut BoxFragmentBuilder,
        placement: OutsideMarkerPlacement<'_>,
    ) {
        let marker = self.Object();
        marker
            .ListLayout()
            .PositionOutsideMarker(marker, result, builder, placement);
    }

    fn FromMarkerLayoutObject(marker: *mut LayoutBox) -> Self {
        Self {
            marker_layout_object_: Member::from_ptr(marker),
        }
    }

    // cpp: layoutng/internal/unpositioned_list_marker.h:57
    pub fn is_non_null(&self) -> bool {
        !self.marker_layout_object_.Get().is_null()
    }

    pub fn is_present(&self) -> bool {
        self.is_non_null()
    }

    fn MarkerLayoutObject(&self) -> *mut LayoutBox {
        self.marker_layout_object_.Get()
    }

    // cpp: layoutng_block/unpositioned_list_marker.cc:216-218
    // A record member: base's trace bindings call it, so it stays with the type.
    pub fn Trace(&self, visitor: &mut Visitor) {
        visitor.Trace(&self.marker_layout_object_);
    }
}
