// Copyright 2024 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//
// Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// third_party/blink/renderer/core/layout/{paginated_root,page_container,
// page_border_box}_layout_algorithm.cc and pagination_state.cc.
use crate::{
    geometry::{CalculateSafePrintableInset, PageBoxSpace},
    PageContainerEngine, PageContainerLayoutParams, PageContainerMeasureParams, PageContent,
    PageGeometry,
};
use layout_base::{
    block_break_token::BlockBreakToken,
    box_fragment_builder::BoxFragmentBuilder,
    internal::{
        block_node::BlockNode,
        layout_algorithm::{LayoutAlgorithm, LayoutAlgorithmParams},
        layout_algorithm_set::ILayoutAlgorithmEngine,
        layout_view::LayoutView,
    },
    layout_engine::document_lease::StyleForPageMargins,
    layout_result::LayoutResult,
    physical_fragment::BoxType,
};
use layout_geometry::geometry::{
    fragment_geometry::FragmentGeometry, logical_size::LogicalSize,
    writing_mode_converter::WritingModeConverter,
};

type PageAlgorithm = LayoutAlgorithm<BlockNode, BoxFragmentBuilder, BlockBreakToken>;

impl<'a>
    ILayoutAlgorithmEngine<
        PageContainerLayoutParams<'a>,
        PageContainerMeasureParams<'a>,
        *const LayoutResult,
        PageGeometry,
    > for PageContainerEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    // paginated_root_layout_algorithm.cc:228-269. Ignore the entire
    // author page style if it leaves no usable content area.
    fn Measure(&self, input: PageContainerMeasureParams<'a>) -> PageGeometry {
        let _trace = browser_tracing::span("layout", "page_container.Measure");
        let safe_inset = CalculateSafePrintableInset(input.print);
        input
            .styled_page
            .and_then(|page| {
                PageGeometry::Resolve(input.document_mode, page, safe_inset, input.print)
            })
            .unwrap_or_else(|| {
                PageGeometry::DefaultSheet(input.document_mode, input.print, safe_inset)
            })
    }

    fn Layout(&self, input: PageContainerLayoutParams<'a>) -> *const LayoutResult {
        let _trace = browser_tracing::span("layout", "page_container.Layout");
        let PageContainerLayoutParams {
            index,
            name,
            document,
            node,
            style,
            geometry,
            content,
            counters,
        } = input;
        assert!(document.IsView());
        let view = document.GetLayoutBox().cast::<LayoutView>();
        let border = match content {
            PageContent::Area(result) => {
                // page_border_box_layout_algorithm.cc:44-64. Decorations
                // participate in the print transform, never in stitched offsets.
                let fragment = result.GetPhysicalFragment();
                debug_assert_eq!(fragment.GetBoxType(), BoxType::kPageArea);
                let converter = WritingModeConverter::from_logical_size(
                    node.Style().GetWritingDirection(),
                    geometry.border.border_box_size,
                );
                let origin = converter.ToLogicalOffset(Default::default(), fragment.Size());
                let border = unsafe { &mut *view }.CreateAnonymousPageLayoutObject(node.Style());
                WrapPageBox(
                    BlockNode::new(border.cast()),
                    BoxType::kPageBorderBox,
                    &geometry.border,
                    geometry.container.border_box_size,
                    |builder| builder.AddResultAtOffset(result, origin),
                )
            }
            PageContent::ExistingBorder(border) => {
                // page_container_layout_algorithm.cc:248-259. Reuse the
                // complete border box, including positioned descendants.
                unsafe { &*border.OwnerLayoutBox() }.GetLayoutResult(0)
            }
        };
        WrapPageBox(
            node,
            BoxType::kPageContainer,
            &geometry.container,
            geometry.container.border_box_size,
            |builder| {
                builder.SetPageTargetScale(geometry.target_scale);
                builder.AddResultAtOffset(unsafe { &*border }, geometry.offset);
                if let Some(styles) =
                    style.and_then(|style| StyleForPageMargins(index, &name, style))
                {
                    crate::margins::LayoutMarginBoxes(
                        builder,
                        view,
                        geometry.margins,
                        geometry.safe_inset,
                        &styles,
                        counters,
                    );
                }
            },
        )
    }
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
