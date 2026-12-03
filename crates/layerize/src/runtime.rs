//! Production bindings of the main-half translations to Paint's native
//! values (PaintArtifact chunks, display items and property-node handles),
//! concrete over the one commit family (`MainFamily`) and the `SkRegion`
//! Skia value backend.

pub mod paint;
/// Main paint services (PAC, chunk conversion, GeometryMapper, main Layer
/// services), owned by LayerizeEngine.
pub mod paint_services;
pub(crate) mod main_endpoint;
pub(crate) mod main_frame_lifecycle;
pub(crate) mod main_host;
/// Construction values of the main paint services (Blink/cc feature state,
/// Skia paint diagnostics).
pub(crate) mod main_paint_config;
/// The main half's construction values (Blink LayerTreeView::Initialize inputs).
pub mod main_host_params;
pub(crate) mod pac_scroll;
/// ProxyMain (cc/trees/proxy_main.cc), the main half of the commit protocol.
pub mod proxy_main;
