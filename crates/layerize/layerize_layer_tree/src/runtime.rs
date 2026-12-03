//! The main cc runtime the main layer tree runs on: LayerTreeHost (main),
//! the cc main layer services and the cc-side paint values. The cc::Proxy,
//! the ProxyMain state it reaches and the PAC scroll callbacks are commit
//! vocabulary (`layerize_commit::runtime`), aliased here at their paths.

pub use layerize_commit::runtime::{layer_tree_host_proxy, pac_scroll, proxy_main_state};

/// cc-side paint values: cc/paint, cc::Scrollbar, the ForeignLayer cc layer
/// owner and the Skia CPU paint platform.
pub mod paint;
/// The cc main layer services (MainLayerServices).
pub mod paint_services;
/// cc LayerTreeHost, main side (cc/trees/layer_tree_host.h:146-1198).
pub mod main_host;
/// Construction values of the main paint services (Blink/cc feature state,
/// Skia paint diagnostics).
pub mod main_paint_config;
/// The boundary-6 main-layer tree the impl TreeSynchronizer walks during
/// FinishCommit (`layerize_commit::main_layer_tree`).
pub mod commit_layer_tree;
