// Copyright 2017 The Chromium Authors
// Copyright 2024 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//
// Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// third_party/blink/renderer/core/layout/{paginated_root,page_container,
// page_border_box}_layout_algorithm.cc and pagination_state.cc.
use crate::{
    PageContainerLayoutParams, PageContainerMeasureParams, PageContent, PageCounters,
    PagedLayoutEngine,
};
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
    layout_engine::document_lease::StyleForPage,
    layout_engine::FragmentainerPass,
    layout_result::{EStatus, LayoutResult},
    physical_box_fragment::PhysicalBoxFragment,
    physical_fragment::BoxType,
};
use layout_geometry::geometry::logical_size::{LogicalSize, ToLogicalSize, ToPhysicalSize};
use layout_geometry::geometry::writing_mode_converter::WritingModeConverter;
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
        let mut flow = FragmentainerPass::new(self.area.as_ref(), null());
        let mut name = AtomicString::default();
        let mut index = 0;
        let mut converter =
            WritingModeConverter::new(params.space.GetWritingDirection(), Default::default());
        loop {
            let page = self.LayoutPage(
                builder,
                index,
                &name,
                PageInput::Flow(&mut flow),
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
            if !flow.Advance() {
                break;
            }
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
                let replacement = self.LayoutPage(
                    builder,
                    index,
                    &name,
                    PageInput::Existing(GetPageBorderBox(page)),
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
        let mut flow = FragmentainerPass::Positioned(params.previous.GetBreakToken(), params.layout_area);
        let page = self.LayoutPage(
            params.container,
            params.index as usize,
            &params.previous.PropagatedPageName(),
            PageInput::Flow(&mut flow),
            &mut counters,
        );
        *params.needs_total = counters.NeedsTotalPageCount();
        page
    }
}

enum PageInput<'a, 'engine> {
    Flow(&'a mut FragmentainerPass<'engine>),
    Existing(&'a PhysicalBoxFragment),
}

impl PagedLayoutEngine {
    // Blink paginated_root_layout_algorithm.cc:55-80,165-190. Reuse the
    // incoming token and the anonymous sizing box if the name changes.
    // Only the accepted attempt gets a border box.
    fn LayoutPage(
        &self,
        root: &BoxFragmentBuilder,
        index: usize,
        assumed_name: &AtomicString,
        mut content: PageInput<'_, '_>,
        counters: &mut PageCounters,
    ) -> *const PhysicalBoxFragment {
        let parent = root.GetConstraintSpace();
        let owner = root.Node();
        assert!(owner.IsView());
        let view = owner.GetLayoutBox().cast::<LayoutView>();
        let print = unsafe { &*view }
            .DocumentLayoutFacts()
            .print_params
            .expect("paginated root requires print parameters");
        let mut resolved = StyleForPage(index, assumed_name);
        let style = resolved
            .as_ref()
            .map(|s| unsafe { &*s.Get() })
            .unwrap_or(root.Style());
        let container = unsafe { &mut *view }.CreateAnonymousPageLayoutObject(style);
        let node = BlockNode::new(container.cast());
        for attempt in 0..=1 {
            let geometry = self.container.Measure(PageContainerMeasureParams {
                index,
                print: &print,
                document_mode: parent.GetWritingMode(),
                styled_page: resolved.as_ref().map(|_| &node),
            });
            let style = resolved.as_ref().filter(|_| geometry.use_page_style);
            if resolved.is_some() && style.is_none() {
                unsafe { &mut *container }
                    .SetStyleWithChanges(root.Style(), ApplyStyleChanges::kNo);
            }
            let size = geometry.area;
            let (name, content) = match &mut content {
                PageInput::Flow(flow) => {
                    // pagination_utils.cc:208-243, local_frame_view.cc:3612-3638.
                    // Only the first area sets the initial containing block.
                    if index == 0 {
                        let physical = ToPhysicalSize(size, parent.GetWritingMode());
                        unsafe { &mut *view }.SetInitialContainingBlockSizeForPrinting(physical);
                    }
                    let (result, fragment) = LayoutArea(root, size, flow);
                    let actual = fragment.PropagatedPageName();
                    if resolved.is_some() && *assumed_name != actual && attempt == 0 {
                        resolved = StyleForPage(index, &actual);
                        let style = resolved
                            .as_ref()
                            .map(|s| unsafe { &*s.Get() })
                            .unwrap_or(root.Style());
                        unsafe { &mut *container }
                            .SetStyleWithChanges(style, ApplyStyleChanges::kNo);
                        continue;
                    }
                    if index == 0 {
                        // The selected area algorithm may adjust the proposed size.
                        unsafe { &mut *view }
                            .SetInitialContainingBlockSizeForPrinting(fragment.Size());
                    }
                    (actual, PageContent::Area(result))
                }
                PageInput::Existing(border) => (
                    GetPageArea(border).PropagatedPageName(),
                    PageContent::ExistingBorder(border),
                ),
            };
            // Only the accepted area enters the page counter scope. Rejected
            // names never allocate a border box or consume the incoming break.
            counters.EnterPage(style.map(|_| node.Style()));
            let page = self.container.Layout(PageContainerLayoutParams {
                index,
                name,
                document: &owner,
                node,
                style,
                geometry,
                content,
                counters,
            });
            let page = unsafe { page.as_ref() }.expect("missing page container result");
            assert_eq!(page.Status(), EStatus::kSuccess);
            let fragment = page.GetPhysicalFragment();
            assert!(fragment.IsBox());
            assert_eq!(fragment.GetBoxType(), BoxType::kPageContainer);
            return To::<PhysicalBoxFragment>(fragment as *const _);
        }
        unreachable!()
    }
}

// page_border_box_layout_algorithm.cc:24-63,66-103. A fresh anonymous
// fragmentation context keeps its own break token. An extra page receives
// the positioning algorithm instead of resuming ordinary document flow.
fn LayoutArea<'a>(
    root: &BoxFragmentBuilder,
    size: LogicalSize,
    flow: &'a mut FragmentainerPass<'_>,
) -> (&'a LayoutResult, &'a PhysicalBoxFragment) {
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
    flow.Layout(LayoutAlgorithmParams::new(node, &geometry, &space))
}
