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
//!
//! It also owns each frame's Window: `window_agent` is the Agent
//! (core/execution_context/window_agent.cc with the Agent's
//! ScriptController: the ScriptEngine, the Window factory, the Window
//! registry and garbage collection) whose `InitializeWindow` is the one path
//! that creates or reuses a frame's `local_dom_window::LocalDOMWindow`
//! (document_loader.cc InitializeWindow); `window_interaction` is a Window's
//! interaction services and `window_proxy` its frame's WindowProxy. The
//! embedding keeps the frame tree and reaches a Window's frame through the
//! `local_dom_window::DOMWindowFrame` facet it implements.

mod classic_pending_script;
pub mod document_pipeline;
pub mod dom_mutation;
pub mod dynamic_scripts;
pub mod local_dom_window;
pub mod navigation_window;
pub mod window_agent;
pub mod window_interaction;
pub mod window_proxy;
pub mod script_execution;
pub mod script_scheduler;

pub use document_pipeline::{
    DocumentPipeline, LoaderExecutor, LoaderScriptExecutor, LoaderScriptHost, LoaderScriptServices,
    ParserServices, ScriptLoadingHost,
};
