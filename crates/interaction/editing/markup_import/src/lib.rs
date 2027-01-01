//! Parse markup for an editing transaction in the destination document.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! serialization.cc:468-527,783-949, insert_commands.cc:65-133.
//!
//! Pass `Box::new(MarkupImportEngine)` to `EditingEngine::new`. A custom
//! importer can inspect the borrowed source and delegate with
//! `MarkupImportEngine.Import(context)` to retain the native policy.
#![allow(non_snake_case)]

mod clipboard;
mod fragment;
mod staging;

pub use clipboard::CreateClipboardWriterMarkup;
pub use interaction_editing_core::core::editing::serializers::markup_import::{
    IMarkupImportEngine, MarkupImportContext, MarkupImportResult, MarkupSource,
};
pub use staging::CreateStrictlyProcessedMarkupWithContext;

pub struct MarkupImportEngine;

impl IMarkupImportEngine for MarkupImportEngine {
    fn Import(&self, ctx: &MarkupImportContext<'_>) -> MarkupImportResult {
        use html_parser::parser::parser_content_policy::ParserContentPolicy;
        match &ctx.source {
            MarkupSource::InsertHTML => fragment::Parse(
                ctx.document,
                ctx.markup,
                ParserContentPolicy::AllowScriptingContent,
            )
            .map(Some),
            MarkupSource::ClipboardImage => fragment::Parse(
                ctx.document,
                ctx.markup,
                ParserContentPolicy::DisallowScriptingAndPluginContent,
            )
            .map(Some),
            MarkupSource::Sanitized {
                host,
                offsets,
                base_url,
            } => {
                let Some(exporter) = ctx.exporter else {
                    return Ok(None);
                };
                staging::Import(
                    exporter,
                    *host,
                    ctx.document,
                    ctx.markup,
                    offsets.start,
                    offsets.end,
                    base_url,
                )
            }
        }
    }
}
