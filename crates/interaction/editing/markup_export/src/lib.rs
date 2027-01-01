//! Serialize a node or a prepared selection directly from the live DOM.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! markup_accumulator.cc:93-785, serialization.cc:228-327,783-949.
//!
//! Supply Box::new(MarkupExportEngine) to EditingEngine::new. A custom
//! writer can delegate individual ranges to MarkupExportEngine.SerializeRange(ctx).
#![allow(non_snake_case)]

#[cfg(test)]
mod accumulator_tests;
mod geometry;
mod markup_accumulator;
mod markup_formatter;
mod markup_namespace;
mod markup_range;
mod styled_markup_accumulator;
mod styled_markup_serializer;
#[cfg(test)]
mod styled_tests;

pub use interaction_editing_core::core::editing::serializers::markup_export::{
    CreateMarkupOptions, IMarkupExportEngine, MarkupNodeContext, MarkupRangeContext,
    MarkupRangeResult, MarkupRangeSource, ResolveUrls, SerializationError, SerializationType,
};
pub use markup_accumulator::SerializeToXMLString;

pub struct MarkupExportEngine;
impl IMarkupExportEngine for MarkupExportEngine {
    fn SerializeNode(&self, ctx: &MarkupNodeContext<'_>) -> Vec<u16> {
        markup_accumulator::CreateMarkup(
            &markup_accumulator::MarkupDocument(ctx.document),
            ctx.node,
            false,
            ctx.resolve_urls,
        )
    }
    fn SerializeRange(&self, ctx: &MarkupRangeContext<'_>) -> MarkupRangeResult {
        geometry::Serialize(ctx)
    }
}
