// Copyright 2024 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//! Measure anonymous page content and lay out one page area with
//! block formatting. The caller supplies the page size and break token.
//!
//! ```
//! use page_area::PageAreaEngine;
//! use layout_base::internal::layout_algorithm_set::BlockAlgorithm;
//!
//! let content: Box<BlockAlgorithm> = Box::new(PageAreaEngine);
//! assert_eq!(content.PerformanceOwner(), "page_area");
//! ```
#![allow(non_snake_case)]

use block_flow::BlockLayoutAlgorithm;
use layout_base::{
    internal::{
        layout_algorithm_set::{BlockLayoutParams, BlockMeasureParams, ILayoutAlgorithmEngine},
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
    physical_fragment::BoxType,
};

#[derive(Default)]
pub struct PageAreaEngine;

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>> for PageAreaEngine {
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    // Intrinsic content sizing uses the same block flow as the page.
    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        let _trace = browser_tracing::span("layout", "page_area.Measure");
        BlockLayoutAlgorithm::new(input.params).ComputeMinMaxSizes(input.float_input)
    }

    // Blink core/layout/page_border_box_layout_algorithm.cc:42-46.
    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        let _trace = browser_tracing::span("layout", "page_area.Layout");
        let mut area = BlockLayoutAlgorithm::new(params);
        area.SetBoxType(BoxType::kPageArea);
        area.Layout()
    }
}
