#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

//! Layerize: the main-thread half of the compositor.
//!
//! Chromium runs PaintArtifactCompositor::Update and the cc LayerTreeHost side
//! of the commit on the main thread (local_frame_view.cc:2965-2975,3348;
//! cc/trees/proxy_main.cc:174-580 BeginMainFrame). This crate is that half. The impl
//! half (`compositor`) may name only [`commit`], the values that cross the
//! ProxyMain -> ProxyImpl commit.
//!
//! The Page names only the engine's doors (`LayerizeEngine::Apply`,
//! `Update`, `Query`, construction and `Shutdown`), the [`mutation`] and
//! [`queries`] topics, the ProxyMain [`host`] and [`commit`].
//!
//! Packages (one-way): `layerize` (this facade) -> `layerize_compositing`
//! (Blink PaintArtifactCompositor, raster invalidation, paint bindings and
//! services) -> `layerize_commit` (the cc commit vocabulary: proxy
//! messages, ProtectedCommitLease, ProxyMainState) -> `layerize_layer_tree`
//! (the main cc layer tree, LayerTreeHost, CommitState, AnimationHost,
//! re-exported by `layerize_commit`). The compositor names only
//! `layerize_commit`.

/// The commit vocabulary crossing ProxyMain -> ProxyImpl (boundary 6).
pub use layerize_commit as commit;
// Module paths of the lower packages the engine names.
use layerize_commit::cc;
use layerize_compositing::third_party;
mod layerize_engine;
/// Fixtures of the unit tests (layerize_compositing's hidden `testing`).
#[cfg(test)]
use layerize_compositing::testing;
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
/// LayerTreeView::Initialize supplies, `CreateThreaded`, ProxyMain with its
/// Send + Sync request state (ProxyMainState), and the cc::LayerTreeHostClient
/// ProxyMain calls directly.
pub mod host {
    pub use crate::layerize_engine::assembly;
    pub use crate::layerize_engine::{
        lifecycle::{ILayerizeEngine, LayerTreeCommit, LayerizeEngine, LayerizeQueries},
        ImageDecodeCallback,
    };
    pub use crate::runtime::main_frame_lifecycle::MainFrameLifecycle;
    pub use crate::runtime::layer_tree_host_client::LayerTreeHostClient;
    pub use crate::runtime::main_host_params::{
        CreateMainHostParams, MainHostParams, ThreadedLayerTreeHost,
    };
    pub use crate::runtime::proxy_main::{MainFrameResult, ProxyMain, ProxyMainState};
}
