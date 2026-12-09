//! Root block-layout entry owned by the block algorithm package.

use super::{
    BlockNode, ConstraintSpaceBuilder, LayoutBox, LayoutUnit, LayoutView, MinMaxSizesFloatInput,
    PhysicalSize, SizeType, ToLogicalSize,
};

impl LayoutView {
    // cpp: layoutng/internal/layout_view_data.cc:34-45
    #[inline(never)]
    pub fn ComputeMinimumWidth(&self) -> LayoutUnit {
        self.CheckIsNotDestroyed();
        let style = self.StyleRef();
        let mode = style.GetWritingMode();
        let mut builder = ConstraintSpaceBuilder::new_without_parent_space(
            mode,
            style.GetWritingDirection(),
            true,
            true,
            false,
        );
        builder.SetContainsAnnotations(self.contains_annotations_);
        let space = builder.ToConstraintSpace();
        BlockNode::new(self as *const LayoutView as *mut LayoutBox)
            .ComputeMinMaxSizes(
                mode,
                SizeType::kIntrinsic,
                &space,
                MinMaxSizesFloatInput::default(),
            )
            .sizes
            .min_size
    }

    // cpp: layoutng/internal/layout_view_layout.cc:113-126
    #[inline(never)]
    pub fn LayoutRoot(&self) {
        self.CheckIsNotDestroyed();
        let style = self.StyleRef();
        let writing_mode = style.GetWritingMode();
        let size = ToLogicalSize(self.InitialContainingBlockSize(), writing_mode);
        let mut builder = ConstraintSpaceBuilder::new_without_parent_space(
            writing_mode,
            style.GetWritingDirection(),
            true,
            true,
            false,
        );
        builder.SetAvailableSize(size);
        builder.SetIsFixedInlineSize(true);
        builder.SetIsFixedBlockSize(true);
        builder.SetContainsAnnotations(self.contains_annotations_);
        let space = builder.ToConstraintSpace();
        BlockNode::new(self as *const LayoutView as *mut LayoutBox).Layout(
            &space,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
        );
    }

    /// The document element's border-box size, the canvas background
    /// positioning area (view_painter.cc PaintRootElementGroup positions the
    /// root background in the root element's box; background_image_geometry.cc
    /// uses the root box's PhysicalBorderBoxRect). Rechrom's LayoutView
    /// carries the document element and LayoutRoot lays it out in a fixed
    /// ICB-sized space; Chromium lays the root element out in the ICB with
    /// an unfixed block size, so its block size is
    /// ComputeBlockSizeForFragment (length_utils.cc:628-655) over the same
    /// layout's intrinsic block size, as BlockLayoutAlgorithm does
    /// (block_layout_algorithm.cc FinishLayout). None before layout.
    #[inline(never)]
    pub fn DocumentElementBorderBoxSize(&self) -> Option<PhysicalSize> {
        self.CheckIsNotDestroyed();
        let result = unsafe { self.GetSingleCachedLayoutResult().as_ref() }?;
        let style = self.StyleRef();
        let writing_mode = style.GetWritingMode();
        let size = ToLogicalSize(self.InitialContainingBlockSize(), writing_mode);
        let mut builder = ConstraintSpaceBuilder::new_without_parent_space(
            writing_mode,
            style.GetWritingDirection(),
            true,
            true,
            false,
        );
        // SetAvailableSize also sets the percentage resolution size.
        builder.SetAvailableSize(size);
        builder.SetIsFixedInlineSize(true);
        let space = builder.ToConstraintSpace();
        let node = BlockNode::new(self as *const LayoutView as *mut LayoutBox);
        let border_padding = crate::internal::length_utils::ComputeBorders(&space, &node)
            + crate::internal::length_utils::ComputePadding(&space, style);
        let intrinsic_block_size = result.IntrinsicBlockSize();
        let mut block_size = crate::internal::length_utils::ComputeBlockSizeForFragment(
            &space,
            &node,
            &border_padding,
            intrinsic_block_size,
            size.inline_size,
            foundation::kIndefiniteSize,
        );
        if block_size == foundation::kIndefiniteSize {
            block_size = intrinsic_block_size;
        }
        Some(layout_geometry::geometry::logical_size::ToPhysicalSize(
            layout_geometry::geometry::logical_size::LogicalSize {
                inline_size: size.inline_size,
                block_size,
            },
            writing_mode,
        ))
    }
}
