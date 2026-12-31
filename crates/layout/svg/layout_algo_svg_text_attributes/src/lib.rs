//! Attribute resolution for InlineNode::CollectInlines and FindSvgTextChunks.
#![allow(non_snake_case)]

mod svg_text_layout_attributes_builder;

use layout_base::internal::svg_text_attributes_request::{
    SvgTextAttributesBuildRequest, SvgTextAttributesBuildResult,
};
use svg_text_layout_attributes_builder::SvgTextLayoutAttributesBuilder;

// Kept: embedder-selected SvgTextLayoutAttributesBuilder, impl in layout_algo_svg_text_attributes.
pub trait ISvgTextAttributesEngine: Send + Sync {
    fn Build(&self, request: &SvgTextAttributesBuildRequest<'_>) -> SvgTextAttributesBuildResult;
}

pub struct SvgTextAttributesEngine;

impl ISvgTextAttributesEngine for SvgTextAttributesEngine {
    fn Build(&self, request: &SvgTextAttributesBuildRequest<'_>) -> SvgTextAttributesBuildResult {
        let _trace = browser_tracing::span("layout", "layout_algo_svg_text_attributes.BuildTextAttributes");
        // core/layout/svg/svg_text_layout_attributes_builder.cc:234-417.
        let mut builder = SvgTextLayoutAttributesBuilder::new(request.node);
        builder.Build(request.text, request.items);
        builder.Finish(request.include_ifc_offsets)
    }
}
