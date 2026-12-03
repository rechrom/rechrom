//! The cc main-side commit plumbing both the main layer tree and the
//! ProxyMain host name: the cc::Proxy the main LayerTreeHost holds, the
//! ProxyMain state it posts to, and the PAC scroll callbacks the cc
//! ScrollTree holds. The main LayerTreeHost itself, its layer services and
//! the paint platform live in `layerize_layer_tree::runtime`.

/// The cc::Proxy the main LayerTreeHost holds (LayerTreeHost::proxy_).
pub mod layer_tree_host_proxy;
/// The cc::ScrollCallbacks of PaintArtifactCompositor, held by the cc
/// ScrollTree (`property_tree::PacScrollCallbacks`).
pub mod pac_scroll;
/// The ProxyMain members the LayerTreeHost's Proxy reaches (ProxyMainState).
pub mod proxy_main_state;
