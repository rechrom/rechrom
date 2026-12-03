//! The main cc runtime the main layer tree runs on: LayerTreeHost (main),
//! its cc::Proxy, the cc main layer services and the cc-side paint values.
//! None of it names a Blink compositing type; the ProxyMain state behind the
//! cc::Proxy lives in `layerize_commit`.

/// cc-side paint values: cc/paint, cc::Scrollbar, the ForeignLayer cc layer
/// owner and the Skia CPU paint platform.
pub mod paint;
/// The cc main layer services (MainLayerServices).
pub mod paint_services;
/// The cc::Proxy the main LayerTreeHost holds (LayerTreeHost::proxy_).
pub mod layer_tree_host_proxy;
/// cc LayerTreeHost, main side (cc/trees/layer_tree_host.h:146-1198).
pub mod main_host;
/// Construction values of the main paint services (Blink/cc feature state,
/// Skia paint diagnostics).
pub mod main_paint_config;
/// The cc::ScrollCallbacks of PaintArtifactCompositor, held by the cc
/// ScrollTree (`property_tree::PacScrollCallbacks`).
pub mod pac_scroll;
