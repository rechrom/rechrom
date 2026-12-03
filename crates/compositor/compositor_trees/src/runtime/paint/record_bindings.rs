//! Impl-side trait bindings of the cc/paint values in `layerize_commit::paint`
//! (HostImpl image facets; the TileManager facets live with their traits in
//! compositor_tile, the PictureLayerImpl worklet facet and
//! the PictureLayer NodeInfo facet). The values are shared by both halves; the
//! traits are compositor-local, so their impls live here.
use super::{CpuDrawImage, CpuPaintImage, WorkletPropertyKey, WorkletPropertyValue};
use layerize_commit::geometry::Rect;
use crate::cc::trees::layer_tree_host_impl::services::ContentColorUsage;

