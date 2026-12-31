#![allow(non_snake_case)]

use std::ops::{Deref, DerefMut};

use foundation::PhysicalSize;
use layout_base::block_break_token::BlockBreakToken;
use layout_base::box_fragment_builder::BoxFragmentBuilder;
use layout_base::internal::block_node::BlockNode;
use layout_base::internal::constraint_space_builder::ConstraintSpaceBuilder;
use layout_base::internal::layout_algorithm::{LayoutAlgorithm, LayoutAlgorithmParams};
use layout_base::internal::layout_input::MediaChildKind;
use layout_base::internal::layout_replaced::LayoutMedia;
use layout_base::internal::length_utils::ShrinkLogicalSize;
use layout_base::layout_result::LayoutResult;
use layout_geometry::geometry::{
    logical_rect::LogicalRect, writing_mode_converter::WritingModeConverter,
};

// cpp: layoutng_replaced/replaced_layout_algorithm.h:18-28
#[repr(C)]
pub struct ReplacedLayoutAlgorithm {
    base: LayoutAlgorithm<BlockNode, BoxFragmentBuilder, BlockBreakToken>,
}

const _: () = assert!(std::mem::offset_of!(ReplacedLayoutAlgorithm, base) == 0);

impl Deref for ReplacedLayoutAlgorithm {
    type Target = LayoutAlgorithm<BlockNode, BoxFragmentBuilder, BlockBreakToken>;

    fn deref(&self) -> &Self::Target {
        &self.base
    }
}

impl DerefMut for ReplacedLayoutAlgorithm {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.base
    }
}

impl ReplacedLayoutAlgorithm {
    // cpp: layoutng_replaced/replaced_layout_algorithm.h:21-21
    // cpp: layoutng_replaced/replaced_layout_algorithm.cc:13-17
    pub fn new(params: &LayoutAlgorithmParams) -> Self {
        let base = LayoutAlgorithm::from_params(params);
        debug_assert!(params.space.IsNewFormattingContext());
        Self { base }
    }

    // cpp: layoutng_replaced/replaced_layout_algorithm.h:24-24
    // cpp: layoutng_replaced/replaced_layout_algorithm.cc:19-23
    pub fn Layout(&mut self) -> *const LayoutResult {
        debug_assert!(
            self.GetBreakToken().is_null() || unsafe { &*self.GetBreakToken() }.IsBreakBefore()
        );
        if self.Node().IsMedia() {
            self.LayoutMediaChildren();
        }
        self.base.container_builder_.ToBoxFragment()
    }

    // Source: core/layout/replaced_layout_algorithm.cc:70-105.
    fn LayoutMediaChildren(&mut self) {
        let converter = WritingModeConverter::from_logical_size(
            self.GetConstraintSpace().GetWritingDirection(),
            *self.base.container_builder_.Size(),
        );
        let logical_rect = LogicalRect::new(
            self.BorderPadding().StartOffset(),
            ShrinkLogicalSize(*self.base.container_builder_.Size(), self.BorderPadding()),
        );
        let rect = converter.ToPhysicalRect(logical_rect);
        let media = unsafe { &*self.Node().GetLayoutBox().cast::<LayoutMedia>() };
        let mut child = self.Node().FirstChild();
        while child.is_non_null() {
            let mut width = rect.size.width;
            // IsA<MediaControlsElement>(child.GetDOMNode()).
            let element = unsafe { &*child.GetLayoutBox() }
                .GetNode()
                .filter(|node| node.IsElementNode());
            assert!(element.is_some(), "native media child is an element");
            if element.and_then(|element| element.MediaChildKind())
                == Some(MediaChildKind::Controls)
            {
                width = media.ComputePanelWidth(&rect);
            }
            let mut builder = ConstraintSpaceBuilder::new_without_parent_space(
                self.GetConstraintSpace().GetWritingMode(),
                child.Style().GetWritingDirection(),
                true,
                true,
                false,
            );
            builder.SetAvailableSize(
                converter.ToLogicalSize(PhysicalSize::new(width, rect.size.height)),
            );
            builder.SetIsFixedInlineSize(true);
            builder.SetIsFixedBlockSize(true);
            let child_node = BlockNode::from(child.clone());
            let result = child_node.Layout(
                &builder.ToConstraintSpace(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
            );
            let result = unsafe { &*result };
            let offset =
                converter.ToLogicalOffset(rect.offset, result.GetPhysicalFragment().Size());
            self.base
                .container_builder_
                .AddResultAtOffset(result, offset);
            child = child.NextSibling();
        }
    }
}
