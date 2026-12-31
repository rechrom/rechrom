//! The main cc runtime of `layerize_layer_tree` (LayerTreeHost main, its
//! cc::Proxy, the main layer services and the cc-side paint values),
//! re-exported under its existing paths, and the ProxyMain state that
//! implements that cc::Proxy.

pub use layerize_layer_tree::runtime::*;

/// The ProxyMain members the LayerTreeHost's Proxy reaches (ProxyMainState).
pub mod proxy_main_state;
