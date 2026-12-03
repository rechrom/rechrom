//! The main-thread cc layer tree: cc/layers (Layer and its subclasses,
//! RecordingSource, LayerListIterator) and the main LayerTreeHost with its
//! cc main layer services and the Skia CPU paint platform.
//!
//! PaintArtifactCompositor (`layerize_compositing`) builds and updates these
//! layers; LayerTreeHost::WillCommit hands them to the impl thread inside the
//! protected commit sequence. The impl TreeSynchronizer reaches them only
//! through the boundary-6 main-layer tree interface of `layerize_commit`
//! (`main_layer_tree`: TreeSynchronizer walks the main LayerTreeHost's layer
//! list and calls the virtual Layer::CreateLayerImpl and
//! Layer::PushPropertiesTo, cc/trees/tree_synchronizer.cc:66-100,155-169),
//! which `runtime::commit_layer_tree` implements. Nothing here names a Blink
//! compositing type or an impl-side class.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
#[cfg(test)]
use layout_base as _;

/// Main-thread cc translations: cc/layers (Layer side).
pub mod cc;
/// The main cc runtime: LayerTreeHost (main), the cc main layer services and
/// the cc-side paint platform.
pub mod runtime;
mod skia_path;

// The commit vocabulary the main layer translations name under their
// Chromium-relative module paths (crate-local aliases only).
use layerize_commit::{
    animation_host, commit_state, compositor_commit_data, damage_reason, draw_property_utils,
    event_listener_properties, geometry, input_types, layer_impl_factory, layer_tree_debug_state,
    layer_tree_settings, layer_value_backend, main_callbacks, main_effects, main_layer_tree,
    page_scale_animation,
    paint, property_ids, property_tree_services, property_types, protected_sequence_synchronizer,
    push_properties, scroll_source_type, skia_region, transform, ui_resource, values,
    view_transition_request, viewport_property_ids, viz_metadata, ContentColorUsage,
    MainPropertyTrees, ScrollOffsetMap,
};

/// The main cc::Layer owners and their type families, by their Chromium
/// module names (cc/layers/layer.h:90-1274; cc/input/scrollbar.h).
pub mod layers {
    pub use crate::cc::input::scrollbar;
    pub use crate::cc::layers::*;
}
