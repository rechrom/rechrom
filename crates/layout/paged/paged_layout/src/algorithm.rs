// Copyright 2017 The Chromium Authors
// Copyright 2024 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//
// Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// third_party/blink/renderer/core/layout/{paginated_root,page_container,
// page_border_box}_layout_algorithm.cc and pagination_state.cc.
use crate::counters::PageCounters;
use crate::geometry::{PageBoxSpace, PageGeometry};
use crate::PagedLayoutEngine;
use foundation::{AtomicString, LayoutUnit, To, UnsupportedLayout};
use layout_base::{
    block_break_token::BlockBreakToken,
    box_fragment_builder::BoxFragmentBuilder,
    internal::{
        block_node::BlockNode,
        constraint_space::{AutoSizeBehavior, FragmentationType},
        constraint_space_builder::ConstraintSpaceBuilder,
        layout_algorithm::{LayoutAlgorithm, LayoutAlgorithmParams},
        layout_algorithm_set::{
            BlockLayoutParams, BlockMeasureParams, EmptyPageParams, ILayoutAlgorithmEngine,
            IPagedLayoutEngine,
        },
        layout_object::ApplyStyleChanges,
        layout_view::LayoutView,
        length_utils::CalculateInitialFragmentGeometry,
        min_max_sizes::MinMaxSizesResult,
        pagination_utils::{GetPageArea, GetPageBorderBox},
    },
    layout_engine::document_lease::{StyleForPage, StyleForPageMargins},
    layout_result::{EStatus, LayoutResult},
    physical_box_fragment::PhysicalBoxFragment,
    physical_fragment::BoxType,
};
use layout_geometry::geometry::logical_size::{LogicalSize, ToLogicalSize, ToPhysicalSize};
use layout_geometry::geometry::{
    fragment_geometry::FragmentGeometry, writing_mode_converter::WritingModeConverter,
};
use std::ptr::null;

type PageAlgorithm = LayoutAlgorithm<BlockNode, BoxFragmentBuilder, BlockBreakToken>;

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
    for PagedLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    fn RootTraceName(&self) -> Option<&'static str> {
        Some("paged_layout.RootLayout")
    }

    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        let _trace = browser_tracing::span("layout", "paged_layout.Measure");
        self.area.Measure(input)
    }

    // paginated_root_layout_algorithm.cc:29-162. Page origins coincide.
    // Only document content advances in stitched space.
    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        let _trace = browser_tracing::span("layout", "paged_layout.Layout");
        debug_assert!(params.break_token.is_null());
        let mut root = PageAlgorithm::from_params(params);
        let builder = &mut root.container_builder_;
        builder.SetIsBlockFragmentationContextRoot();
        let sheet = params.space.AvailableSize();
        if sheet.inline_size <= LayoutUnit::default() || sheet.block_size <= LayoutUnit::default() {
            std::panic::panic_any(UnsupportedLayout::new("empty printable area"));
        }
        let view = builder.Node().GetLayoutBox().cast::<LayoutView>();
        let mut counters = PageCounters::FirstPass(unsafe { &*view });
        let mut token = null();
        let mut name = AtomicString::default();
        let mut index = 0;
        let mut converter =
            WritingModeConverter::new(params.space.GetWritingDirection(), Default::default());
        loop {
            let (page, next) = LayoutPage(
                builder,
                index,
                &name,
                PageContent::Flow(token, &mut |input| self.area.Layout(input)),
                &mut counters,
            );
            let page = unsafe { &*page };
            if index == 0 {
                // pagination_utils.cc:208-243, paginated_root_layout_algorithm.cc:97-110.
                // Use the accepted area for positioning. The constraint space
                // still supplies the default sheet for subsequent pages.
                let initial = unsafe { &*view }.InitialContainingBlockSizeForPrinting();
                converter.SetOuterSize(initial);
                let size = ToLogicalSize(initial, params.space.GetWritingMode());
                builder.size_.inline_size = size.inline_size;
                builder.SetFragmentsTotalBlockSize(size.block_size);
            }
            name = page.PropagatedPageName();
            index += 1;
            // paginated_root_layout_algorithm.cc:82-90. The physical origin
            // of every in-flow sheet is zero, including in RTL and vertical-rl.
            builder.AddChild(
                page,
                converter.ToLogicalOffset(Default::default(), page.Size()),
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
        builder.HandleOofsAndSpecialDescendants();
        let total = builder.Children().len();
        if counters.NeedsTotalPageCount() || total > index {
            let mut counters = PageCounters::CountPass(total);
            for index in 0..total {
                let link = &builder.Children()[index];
                let offset = link.offset;
                let page = unsafe { &*To::<PhysicalBoxFragment>(link.get()) };
                let name = page.PropagatedPageName();
                let (replacement, _) = LayoutPage(
                    builder,
                    index,
                    &name,
                    PageContent::Existing(GetPageBorderBox(page)),
                    &mut counters,
                );
                let replacement = unsafe { &*replacement };
                debug_assert_eq!(replacement.PropagatedPageName(), name);
                // Keep the propagation from the original content and preserve
                // the positioned descendants already attached to its page area.
                builder.ReplaceChild(index, replacement, offset);
            }
            debug_assert!(!counters.NeedsTotalPageCount());
        }
        builder.ToBoxFragment()
    }
}

impl IPagedLayoutEngine for PagedLayoutEngine {
    fn EmptyPage(&self, params: EmptyPageParams<'_>) -> *const PhysicalBoxFragment {
        let _trace = browser_tracing::span("layout", "paged_layout.EmptyPage");
        // paginated_root_layout_algorithm.cc:165-190. Positioning has
        // no preceding counter context. The parent revisits added pages.
        let mut counters = PageCounters::default();
        let (page, _) = LayoutPage(
            params.container,
            params.index as usize,
            &params.previous.PropagatedPageName(),
            PageContent::Flow(params.previous.GetBreakToken(), params.layout_area),
            &mut counters,
        );
        *params.needs_total = counters.NeedsTotalPageCount();
        page
    }
}

enum PageContent<'a> {
    Flow(
        *const BlockBreakToken,
        &'a mut dyn FnMut(BlockLayoutParams<'_>) -> *const LayoutResult,
    ),
    Existing(&'a PhysicalBoxFragment),
}

// Blink paginated_root_layout_algorithm.cc:55-80,165-190. Reuse the
// incoming token and the anonymous sizing box if the name changes.
// Only the accepted attempt gets a border box.
fn LayoutPage(
    root: &BoxFragmentBuilder,
    index: usize,
    assumed_name: &AtomicString,
    mut content: PageContent<'_>,
    counters: &mut PageCounters,
) -> (*const PhysicalBoxFragment, *const BlockBreakToken) {
    let parent = root.GetConstraintSpace();
    let owner = root.Node();
    assert!(owner.IsView());
    let view = owner.GetLayoutBox().cast::<LayoutView>();
    let mut resolved = StyleForPage(index, assumed_name);
    let style = resolved
        .as_ref()
        .map(|s| unsafe { &*s.Get() })
        .unwrap_or(root.Style());
    let container = unsafe { &mut *view }.CreateAnonymousPageLayoutObject(style);
    let node = BlockNode::new(container.cast());
    for attempt in 0..=1 {
        let geometry = resolved
            .as_ref()
            .and_then(|_| PageGeometry::Resolve(parent, &node));
        let page_style = geometry.as_ref().and(resolved.as_ref());
        let geometry = geometry.unwrap_or_else(|| {
            // paginated_root_layout_algorithm.cc:234-254. Ignore the
            // entire author page style when no usable content area remains.
            if resolved.is_some() {
                unsafe { &mut *container }
                    .SetStyleWithChanges(root.Style(), ApplyStyleChanges::kNo);
            }
            PageGeometry::DefaultSheet(parent.AvailableSize())
        });
        let size = geometry.area;
        let (fragment, border) = match &mut content {
            PageContent::Flow(token, layout) => {
                // pagination_utils.cc:208-243, local_frame_view.cc:3612-3638.
                // Only the first area sets the initial containing block.
                if index == 0 {
                    let physical = ToPhysicalSize(size, parent.GetWritingMode());
                    unsafe { &mut *view }.SetInitialContainingBlockSizeForPrinting(physical);
                }
                let result = unsafe { &*LayoutArea(root, size, *token, *layout) };
                let fragment = unsafe {
                    &*To::<PhysicalBoxFragment>(result.GetPhysicalFragment() as *const _)
                };
                let actual = fragment.PropagatedPageName();
                if resolved.is_some() && *assumed_name != actual && attempt == 0 {
                    resolved = StyleForPage(index, &actual);
                    let style = resolved
                        .as_ref()
                        .map(|s| unsafe { &*s.Get() })
                        .unwrap_or(root.Style());
                    unsafe { &mut *container }.SetStyleWithChanges(style, ApplyStyleChanges::kNo);
                    continue;
                }
                if index == 0 {
                    // The selected area algorithm may adjust the proposed size.
                    unsafe { &mut *view }.SetInitialContainingBlockSizeForPrinting(fragment.Size());
                }
                // page_border_box_layout_algorithm.cc:44-64. Decorations
                // participate in the print transform, never in stitched offsets.
                let converter = WritingModeConverter::from_logical_size(
                    node.Style().GetWritingDirection(),
                    geometry.border.border_box_size,
                );
                let origin = converter.ToLogicalOffset(Default::default(), fragment.Size());
                let border = unsafe { &mut *view }.CreateAnonymousPageLayoutObject(node.Style());
                let result = WrapPageBox(
                    BlockNode::new(border.cast()),
                    BoxType::kPageBorderBox,
                    &geometry.border,
                    geometry.container.border_box_size,
                    |builder| builder.AddResultAtOffset(result, origin),
                );
                (fragment, result)
            }
            PageContent::Existing(border) => {
                // page_container_layout_algorithm.cc:248-259. Reuse the
                // complete border box, including positioned descendants.
                let result = unsafe { &*border.OwnerLayoutBox() }.GetLayoutResult(0);
                (GetPageArea(border), result)
            }
        };
        let actual = fragment.PropagatedPageName();
        let next = fragment.GetBreakToken();
        // Name retries reuse both the incoming token and the counter values.
        counters.EnterPage(page_style.map(|_| node.Style()));
        let page = WrapPageBox(
            node,
            BoxType::kPageContainer,
            &geometry.container,
            geometry.container.border_box_size,
            |builder| {
                builder.AddResultAtOffset(unsafe { &*border }, geometry.offset);
                if let Some(styles) =
                    page_style.and_then(|style| StyleForPageMargins(index, &actual, style))
                {
                    crate::margins::LayoutMarginBoxes(
                        builder,
                        view,
                        geometry.margins,
                        &styles,
                        counters,
                    );
                }
            },
        );
        return (
            To::<PhysicalBoxFragment>(unsafe { &*page }.GetPhysicalFragment() as *const _),
            next,
        );
    }
    unreachable!()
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
    node: BlockNode,
    kind: BoxType,
    geometry: &FragmentGeometry,
    sheet: LogicalSize,
    add_children: impl FnOnce(&mut BoxFragmentBuilder),
) -> *const LayoutResult {
    let mut builder = PageBoxSpace(node.Style(), sheet);
    builder.SetShouldPropagateChildBreakValues(true);
    builder.SetIsPaintedAtomically(kind == BoxType::kPageBorderBox);
    let space = builder.ToConstraintSpace();
    let params = LayoutAlgorithmParams::new(node, geometry, &space);
    let mut wrapper = PageAlgorithm::from_params(&params);
    wrapper.container_builder_.SetBoxType(kind);
    add_children(&mut wrapper.container_builder_);
    let result = wrapper.container_builder_.ToBoxFragment();
    params.node.FinishPageContainerLayout(result);
    result
}
