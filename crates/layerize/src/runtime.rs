//! The facade's main-half runtime: ProxyMain, its construction values and the
//! main-frame lifecycle, plus the module paths of the lower packages the
//! engine names (the cc main host in layerize_commit, the Blink paint
//! bindings and services in layerize_compositing).

pub(crate) use layerize_commit::runtime::{layer_tree_host_proxy, main_host, main_paint_config, pac_scroll};
pub(crate) use layerize_compositing::runtime::{paint, paint_services};
pub(crate) mod main_frame_lifecycle;
/// cc::LayerTreeHostClient, the embedder ProxyMain and LayerTreeHost call.
pub mod layer_tree_host_client;
/// The main half's construction values (Blink LayerTreeView::Initialize inputs).
pub mod main_host_params;
/// ProxyMain (cc/trees/proxy_main.h:38-270), the main half of the commit protocol.
pub mod proxy_main;
