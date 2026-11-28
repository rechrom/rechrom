#![allow(non_snake_case)]

//! Parser and script loading for one document: the parser-blocking,
//! deferred, async and module script schedule (Chromium core/script/
//! script_runner.cc, html_parser_script_runner.cc), script-inserted scripts,
//! the preload scanner hand-off and parser resource discovery
//! (`HTMLParserHost`). `loader::LoaderEngine` creates and drives these per
//! committed document; they know nothing about Page.

mod connected_resources;
#[cfg(test)]
mod dom_mutation;
pub mod dynamic_scripts;
mod preload;
pub mod script_execution;
pub mod script_scheduler;

pub use connected_resources::{
    ConnectedResourceDiscovery, ConnectedResourceEffects, ConnectedScriptPreparer,
};
