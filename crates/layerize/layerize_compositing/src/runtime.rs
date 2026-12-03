//! Production bindings of the main-half translations to Paint's native
//! values (PaintArtifact chunks, display items and property-node handles),
//! concrete over the one commit family (`MainFamily`) and the `SkRegion`
//! Skia value backend.

pub mod paint;
/// Main paint services (PAC, chunk conversion, GeometryMapper), owned by
/// LayerizeEngine, over the cc main layer services.
pub mod paint_services;
// The cc main host, its endpoint, the PAC scroll callbacks and the paint
// construction values, under the paths the translated files name.
pub use layerize_commit::runtime::{layer_tree_host_proxy, main_host, main_paint_config, pac_scroll};
