//! Commit vocabulary shared by the main (Layerize) and impl (compositor)
//! halves: the values that cross ProxyMain::BeginMainFrame ->
//! ProxyImpl::NotifyReadyToCommitOnImpl (`proxy`), the ProtectedCommitLease
//! under which LayerTreeHostImpl::FinishCommit reads main-thread state, and
//! the ProxyMain state behind the main LayerTreeHost's cc::Proxy
//! (`runtime::proxy_main_state`). Nothing here names Blink compositing types.
//!
//! The main cc layer tree, the main LayerTreeHost with the CommitState and
//! ThreadUnsafeCommitState it owns, the cc property trees and the
//! AnimationHost live one package below, in `layerize_layer_tree`, as
//! cc/layers and cc/trees/layer_tree_host sit below cc/trees/proxy_main.h.
//! Every module of that package is re-exported here under the same path, so
//! the impl half (which depends on this package only) names the concrete
//! layer types through the commit vocabulary
//! (cc/trees/commit_state.h:206-208; cc/trees/tree_synchronizer.cc:155-169).
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
#[cfg(test)]
use layout_base as _;

// The layer tree, CommitState, property trees, AnimationHost and the cc value
// re-exports, under their existing paths (`commit_state`, `cc::layers`,
// `layers`, `property_tree`, `animation_host`, ...).
pub use layerize_layer_tree::*;

/// The main cc runtime: the layer tree's LayerTreeHost, cc::Proxy, main layer
/// services and cc-side paint values, plus the ProxyMain state that
/// implements the cc::Proxy.
pub mod runtime;

pub mod layerize_error;
pub mod paint_holding;
pub mod proxy;
