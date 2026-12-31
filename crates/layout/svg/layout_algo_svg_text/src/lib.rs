//! Position SVG text in the collecting builder's physical fragment items.
#![allow(non_snake_case, non_camel_case_types)]

mod path_position_mapper;
mod svg_text_layout_algorithm;

use foundation::PhysicalSize;
use layout_base::fragment_items_builder::FragmentItemWithOffset;
use layout_base::internal::svg_layout_engine::SvgTextLayoutInput;
use svg_text_layout_algorithm::SvgTextLayoutAlgorithm;

// Kept: embedder-selected SvgTextLayoutAlgorithm, impl in layout_algo_svg_text.
pub trait ISvgTextLayoutEngine: Send + Sync {
    fn Layout(
        &self,
        input: SvgTextLayoutInput<'_>,
        items: &mut [FragmentItemWithOffset],
    ) -> PhysicalSize;
}

pub struct SvgTextLayoutEngine;

impl ISvgTextLayoutEngine for SvgTextLayoutEngine {
    fn Layout(
        &self,
        input: SvgTextLayoutInput<'_>,
        items: &mut [FragmentItemWithOffset],
    ) -> PhysicalSize {
        let _trace = browser_tracing::span("layout", "layout_algo_svg_text.TextLayout");
        // core/layout/svg/svg_text_layout_algorithm.cc:25-89,818-885.
        SvgTextLayoutAlgorithm::new(input.node, input.writing_mode).Layout(&input, items)
    }
}
