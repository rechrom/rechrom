#![allow(non_snake_case)]

//! Parser and script loading for one document: the parser-blocking,
//! deferred, async and module script schedule (Chromium core/script/
//! script_runner.cc, html_parser_script_runner.cc), script-inserted scripts,
//! the preload scanner hand-off and parser resource discovery
//! (`HTMLParserHost`).
//!
//! This is the assembly-side implementation of `loader::ScriptHost`
//! (`document_pipeline`): `loader::LoaderEngine` owns the
//! `DocumentPipeline` it creates per committed document and decides when it
//! runs; this crate compiles and runs scripts (`javascript`, `webapi`) and
//! parses style sheets (`style`, `cssom`) for it. It knows nothing about Page.

pub mod document_pipeline;
#[cfg(test)]
mod dom_mutation;
pub mod dynamic_scripts;
pub mod navigation_window;
pub mod window_proxy;
pub mod script_execution;
pub mod script_scheduler;

pub use document_pipeline::{
    DocumentPipeline, LoaderExecutor, LoaderScriptExecutor, LoaderScriptHost, LoaderScriptServices,
    ParserServices, ScriptLoadingHost,
};
