//! The default document engine owns the response stream, policy loader
//! and parser. Document replacement retains the selected parser engine.
#![allow(non_snake_case, non_camel_case_types)]

mod assembly;
mod diagnostic_read_ahead;
mod document_loader;
mod document_policy;
mod static_body;

pub use assembly::{default_document_loader_engine, document_loader_with_parser};
pub use document_loader::DocumentLoader;
