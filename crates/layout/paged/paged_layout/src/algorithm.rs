// Copyright 2017 The Chromium Authors
// Copyright 2024 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//
// Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// third_party/blink/renderer/core/layout/{paginated_root,page_container,
// page_border_box}_layout_algorithm.cc and pagination_state.cc.
use foundation::{AtomicString, LayoutUnit, To, UnsupportedLayout};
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
        length_utils::{CalculateInitialFragmentGeometry, ComputePhysicalMarginsForSize},
    },
    layout_engine::document_lease::StyleForPage,
    layout_result::{EStatus, LayoutResult},
    physical_box_fragment::PhysicalBoxFragment,
    physical_fragment::BoxType,
};
use layout_geometry::geometry::logical_size::{LogicalSize, ToPhysicalSize};
use layout_geometry::geometry::{
    fragment_geometry::FragmentGeometry, logical_offset::LogicalOffset,
};
use layout_style::style::computed_style::ComputedStyle;
use std::ptr::null;

type PageAlgorithm = LayoutAlgorithm<BlockNode, BoxFragmentBuilder, BlockBreakToken>;

// paginated_root_layout_algorithm.cc:29-110,156-162. The host fixes
// the sheet size and supplies zero default margins.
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
    let mut name = AtomicString::default();
    let mut index = 0;
    loop {
        let (page, next) = LayoutPage(builder, index, &name, token, &mut |input| {
            area.Layout(input)
        });
        name = unsafe { &*page }.PropagatedPageName();
        index += 1;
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

// Blink paginated_root_layout_algorithm.cc:55-80,165-190. Reuse the
// incoming token when content selects a different page. Wait until the
// area is final before allocating either anonymous wrapper.
pub(super) fn LayoutPage(
    root: &BoxFragmentBuilder,
    index: usize,
    assumed_name: &AtomicString,
    token: *const BlockBreakToken,
    layout: &mut dyn FnMut(BlockLayoutParams<'_>) -> *const LayoutResult,
) -> (*const PhysicalBoxFragment, *const BlockBreakToken) {
    let mut name = assumed_name.clone();
    let sheet = root.GetConstraintSpace().AvailableSize();
    for attempt in 0..=1 {
        let resolved = StyleForPage(index, &name);
        let style = resolved
            .as_ref()
            .map(|s| unsafe { &*s.Get() })
            .unwrap_or(root.Style());
        let (size, offset) = if resolved.is_some() {
            PageAreaGeometry(root, style)
        } else {
            (sheet, LogicalOffset::default())
        };
        // pagination_utils.cc:208-243, local_frame_view.cc:3612-3638.
        // The first page supplies the initial containing block. At this
        // point its name may still be tentative. Later pages keep it.
        let first_view = (index == 0).then(|| {
            let node = root.Node();
            debug_assert!(node.IsView());
            let view = node.GetLayoutBox().cast::<LayoutView>();
            let physical = ToPhysicalSize(size, root.GetConstraintSpace().GetWritingMode());
            unsafe { &mut *view }.SetInitialContainingBlockSizeForPrinting(physical);
            view
        });
        let result = unsafe { &*LayoutArea(root, size, token, layout) };
        let fragment =
            unsafe { &*To::<PhysicalBoxFragment>(result.GetPhysicalFragment() as *const _) };
        let actual = fragment.PropagatedPageName();
        if resolved.is_some() && name != actual && attempt == 0 {
            name = actual;
            continue;
        }
        if let Some(view) = first_view {
            // A selected page area algorithm can adjust the proposed size.
            unsafe { &mut *view }.SetInitialContainingBlockSizeForPrinting(fragment.Size());
        }
        let next = fragment.GetBreakToken();
        let border = WrapPageBox(
            root,
            style,
            BoxType::kPageBorderBox,
            size,
            LogicalOffset::default(),
            result,
        );
        let page = WrapPageBox(
            root,
            style,
            BoxType::kPageContainer,
            sheet,
            offset,
            unsafe { &*border },
        );
        return (
            To::<PhysicalBoxFragment>(unsafe { &*page }.GetPhysicalFragment() as *const _),
            next,
        );
    }
    unreachable!()
}

// pagination_utils.cc:83-126,159-206, paginated_root_layout_algorithm.cc:
// 232-254. The host fixes the physical sheet size. Percentages on vertical
// margins use its height. Ignore unusable dimensions before rounding up.
fn PageAreaGeometry(
    root: &BoxFragmentBuilder,
    style: &ComputedStyle,
) -> (LogicalSize, LogicalOffset) {
    let parent = root.GetConstraintSpace();
    let sheet = parent.AvailableSize();
    let margins =
        ComputePhysicalMarginsForSize(style, ToPhysicalSize(sheet, parent.GetWritingMode()))
            .ConvertToLogical(parent.GetWritingDirection());
    let mut area = sheet;
    area.Shrink(margins.InlineSum(), margins.BlockSum());
    let unit = LayoutUnit::from_signed(1);
    if area.inline_size < unit || area.block_size < unit {
        return (sheet, LogicalOffset::default());
    }
    area.inline_size = LayoutUnit::from_signed(area.inline_size.Ceil());
    area.block_size = LayoutUnit::from_signed(area.block_size.Ceil());
    (area, margins.StartOffset())
}

// page_border_box_layout_algorithm.cc:24-63,66-103. A fresh anonymous
// fragmentation context keeps its own break token. An extra page receives
// the positioning algorithm instead of resuming ordinary document flow.
fn LayoutArea(
    root: &BoxFragmentBuilder,
    size: LogicalSize,
    token: *const BlockBreakToken,
    layout: &mut dyn FnMut(BlockLayoutParams<'_>) -> *const LayoutResult,
) -> *const LayoutResult {
    let parent = root.GetConstraintSpace();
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
    result
}

// pagination_state.cc:27-40, page_container_layout_algorithm.cc:279-308,
// paginated_root_layout_algorithm.cc:200-206,270-292. Each wrapper is a
// detached anonymous block in the layout heap, with its own cached result.
// The physical fragment retains its block for the lifetime of the page.
fn WrapPageBox(
    root: &BoxFragmentBuilder,
    style: &ComputedStyle,
    kind: BoxType,
    size: LogicalSize,
    offset: LogicalOffset,
    child: &LayoutResult,
) -> *const LayoutResult {
    let owner = root.Node();
    assert!(owner.IsView());
    let view = owner.GetLayoutBox().cast::<LayoutView>();
    let block = unsafe { &mut *view }.CreateAnonymousPageLayoutObject(style);
    let node = BlockNode::new(block.cast());
    // Blink pagination_utils.cc:83-92, paginated_root_layout_algorithm.cc:
    // 270-275 and page_container_layout_algorithm.cc:290-295. Both wrappers
    // must forward break values, including the page area's resolved name.
    let parent = root.GetConstraintSpace();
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
    wrapper.container_builder_.AddResultAtOffset(child, offset);
    let result = wrapper.container_builder_.ToBoxFragment();
    params.node.FinishPageContainerLayout(result);
    result
}
