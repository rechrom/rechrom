// Copyright 2017 The Chromium Authors
// Copyright 2024 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//
// Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// third_party/blink/renderer/core/layout/{paginated_root,page_container,
// page_border_box}_layout_algorithm.cc and pagination_state.cc.
use foundation::{LayoutUnit, To, UnsupportedLayout};
use layout_base::{
    block_break_token::BlockBreakToken,
    box_fragment_builder::BoxFragmentBuilder,
    internal::{
        block_node::BlockNode,
        constraint_space::{
            AutoSizeBehavior, DecorationPercentageResolutionType, FragmentationType,
        },
        constraint_space_builder::ConstraintSpaceBuilder,
        layout_algorithm::{LayoutAlgorithm, LayoutAlgorithmParams},
        layout_algorithm_set::{BlockAlgorithm, BlockLayoutParams},
        layout_view::LayoutView,
        length_utils::CalculateInitialFragmentGeometry,
    },
    layout_result::{EStatus, LayoutResult},
    physical_box_fragment::PhysicalBoxFragment,
    physical_fragment::BoxType,
};
use layout_geometry::geometry::{
    fragment_geometry::FragmentGeometry, logical_offset::LogicalOffset,
};
use std::ptr::null;

type PageAlgorithm = LayoutAlgorithm<BlockNode, BoxFragmentBuilder, BlockBreakToken>;

// paginated_root_layout_algorithm.cc:29-110,156-162. The host fixes
// the content area and supplies no page margins, marks or page counters.
// Page origins coincide. Only document content advances in stitched space.
pub(super) fn Layout(params: BlockLayoutParams<'_>, area: &BlockAlgorithm) -> *const LayoutResult {
    debug_assert!(params.break_token.is_null());
    let mut root = PageAlgorithm::from_params(params);
    let builder = &mut root.container_builder_;
    builder.SetIsBlockFragmentationContextRoot();
    let size = params.space.AvailableSize();
    if size.inline_size <= LayoutUnit::default() || size.block_size <= LayoutUnit::default() {
        std::panic::panic_any(UnsupportedLayout::new("empty printable area"));
    }
    let mut token = null();
    loop {
        let (page, next) = LayoutPage(builder, token, &mut |input| area.Layout(input));
        builder.AddChild(
            unsafe { &*page },
            LogicalOffset::default(),
            None,
            false,
            None,
            null(),
        );
        if next.is_null() {
            break;
        }
        assert!(
            token.is_null()
                || unsafe { (*next).ConsumedBlockSize() > (*token).ConsumedBlockSize() },
            "page content did not advance"
        );
        token = next;
    }
    // Both axes are fixed by the printed frame. Without a count pass,
    // positioning can append extra pages directly to the final builder.
    builder.SetFragmentsTotalBlockSize(size.block_size);
    builder.HandleOofsAndSpecialDescendants();
    builder.ToBoxFragment()
}

// page_border_box_layout_algorithm.cc:24-63,66-103. A fresh anonymous
// fragmentation context keeps its own break token. An extra page receives
// the positioning algorithm instead of resuming ordinary document flow.
pub(super) fn LayoutPage(
    root: &BoxFragmentBuilder,
    token: *const BlockBreakToken,
    layout: &mut dyn FnMut(BlockLayoutParams<'_>) -> *const LayoutResult,
) -> (*const PhysicalBoxFragment, *const BlockBreakToken) {
    let parent = root.GetConstraintSpace();
    let size = parent.AvailableSize();
    let mut builder = ConstraintSpaceBuilder::new(parent, parent.GetWritingDirection(), true);
    builder.SetAvailableSize(size);
    builder.SetPercentageResolutionSize(size);
    builder.SetInlineAutoBehavior(AutoSizeBehavior::kStretchImplicit);
    builder.SetBlockAutoBehavior(AutoSizeBehavior::kStretchImplicit);
    builder.SetFragmentationType(FragmentationType::kFragmentPage);
    builder.SetShouldPropagateChildBreakValues(true);
    builder.SetFragmentainerBlockSizeFromAvailableSize();
    builder.SetIsAnonymous(true);
    let space = builder.ToConstraintSpace();
    let node = root.Node();
    let geometry = CalculateInitialFragmentGeometry(&space, &node, null(), false);
    let mut params = LayoutAlgorithmParams::new(node, &geometry, &space);
    params.break_token = token;
    let result =
        unsafe { layout(&params).as_ref() }.expect("page area layout must return a result");
    assert_eq!(result.Status(), EStatus::kSuccess);
    let fragment = result.GetPhysicalFragment();
    assert_eq!(fragment.GetBoxType(), BoxType::kPageArea);
    let next = unsafe { &*To::<PhysicalBoxFragment>(fragment as *const _) }.GetBreakToken();

    let border = WrapPageBox(root, BoxType::kPageBorderBox, result);
    let page = WrapPageBox(root, BoxType::kPageContainer, unsafe { &*border });
    (
        To::<PhysicalBoxFragment>(unsafe { &*page }.GetPhysicalFragment() as *const _),
        next,
    )
}

// pagination_state.cc:27-40, page_container_layout_algorithm.cc:279-308,
// paginated_root_layout_algorithm.cc:200-206,270-292. Each wrapper is a
// detached anonymous block in the layout heap, with its own cached result.
// The physical fragment retains its block for the lifetime of the page.
fn WrapPageBox(
    root: &BoxFragmentBuilder,
    kind: BoxType,
    child: &LayoutResult,
) -> *const LayoutResult {
    let owner = root.Node();
    assert!(owner.IsView());
    let view = owner.GetLayoutBox().cast::<LayoutView>();
    let block = unsafe { &mut *view }.CreateAnonymousPageLayoutObject(root.Style());
    let node = BlockNode::new(block.cast());
    // Blink pagination_utils.cc:83-92, paginated_root_layout_algorithm.cc:
    // 270-275 and page_container_layout_algorithm.cc:290-295. Both wrappers
    // must forward break values, including the page area's resolved name.
    let parent = root.GetConstraintSpace();
    let size = parent.AvailableSize();
    let mut builder = ConstraintSpaceBuilder::new(parent, parent.GetWritingDirection(), true);
    builder.SetAvailableSize(size);
    builder.SetPercentageResolutionSize(size);
    builder.SetInlineAutoBehavior(AutoSizeBehavior::kStretchImplicit);
    builder.SetBlockAutoBehavior(AutoSizeBehavior::kStretchImplicit);
    builder.SetDecorationPercentageResolutionType(
        DecorationPercentageResolutionType::kContainingBlockSize,
    );
    builder.SetShouldPropagateChildBreakValues(true);
    builder.SetIsPaintedAtomically(kind == BoxType::kPageBorderBox);
    let space = builder.ToConstraintSpace();
    let geometry = FragmentGeometry {
        border_box_size: size,
        ..Default::default()
    };
    let params = LayoutAlgorithmParams::new(node, &geometry, &space);
    let mut wrapper = PageAlgorithm::from_params(&params);
    wrapper.container_builder_.SetBoxType(kind);
    wrapper
        .container_builder_
        .AddResultAtOffset(child, LogicalOffset::default());
    let result = wrapper.container_builder_.ToBoxFragment();
    params.node.FinishPageContainerLayout(result);
    result
}
