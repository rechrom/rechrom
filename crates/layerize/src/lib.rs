#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

//! Layerize: the main-thread half of the compositor.
//!
//! Chromium runs PaintArtifactCompositor::Update and the cc LayerTreeHost side
//! of the commit on the main thread (local_frame_view.cc:2965-2975,3348;
//! cc/trees/proxy_main.cc BeginMainFrame). This crate is that half. The impl
//! half (`compositor`) may name only [`commit`], the values that cross the
//! ProxyMain -> ProxyImpl commit.
//!
//! The Page names only the engine's doors (`LayerizeEngine::Apply`,
//! `Update`, `Query`, construction and `Shutdown`), the [`mutation`] and
//! [`queries`] topics, the ProxyMain [`host`] and [`commit`].

mod adapter;
pub mod third_party;
mod cc;
pub mod commit;
mod skia_path;
mod layerize_engine;
/// Fixtures of the unit tests: hand-built Paint property nodes and a
/// PaintArtifact builder (Blink's paint_property_test_helpers.h and
/// test_paint_artifact.h).
#[cfg(test)]
mod testing;
/// The main-half engine, owned by the Page domain on its document thread.
pub use layerize_engine::LayerizeEngine;
/// Every outside input of the engine (`LayerizeEngine::Apply`) and the
/// values of its lifecycle door (`LayerizeEngine::Update`).
pub mod mutation;
/// The borrowed read view `LayerizeEngine::Query` returns.
pub mod queries;
pub use mutation::{LayerizeMutation, LayerizeUpdateInput, LayerizeUpdateResult};
/// Paint-value bindings, main paint services and the main LayerTreeHost.
/// Private to the engine: the Page reaches them only through the doors.
pub(crate) mod runtime;

/// The ProxyMain host of the main half (boundary 6, cc
/// LayerTreeHost::CreateThreaded): the construction values Blink's
/// LayerTreeView::Initialize supplies, ProxyMain with its Send + Sync request
/// endpoint, and the LayerTreeHostClient traits ProxyMain calls.
pub mod host {
    pub use crate::runtime::main_host_params::{CreateMainHostParams, MainHostParams};
    pub use crate::runtime::proxy_main::{
        MainFrameClient, MainFrameResult, ProxyMain, ProxyMainClient, ProxyMainEndpoint,
    };
}
