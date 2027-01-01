//! Request a fragment from the destination document for an editing transaction.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! serialization.cc:468-527,783-949, insert_commands.cc:65-133.
//!
//! Pass `Box::new(MarkupImportEngine)` to `EditingEngine::new`. A custom
//! importer can inspect the borrowed source and delegate with
//! `MarkupImportEngine.Import(context)` to retain the native policy.
#![allow(non_snake_case)]

pub use interaction_editing_core::core::editing::serializers::markup_import::{
    IMarkupImportEngine, MarkupImportContext, MarkupImportResult, MarkupSource,
};

pub struct MarkupImportEngine;

impl IMarkupImportEngine for MarkupImportEngine {
    fn Import(&self, ctx: &MarkupImportContext<'_>) -> MarkupImportResult {
        ctx.RequestFragment()
    }
}
