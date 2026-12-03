//! Main-thread cc translations (cc/layers Layer side, cc/input Scrollbar).
//! The impl half reaches them through `commit::layers`, because
//! TreeSynchronizer::PushLayerProperties reads these owners inside the
//! protected sequence of LayerTreeHostImpl::FinishCommit.

pub mod input {
    pub use compositor_values::{
        hit_test_opaqueness, layer_selection_bound, main_thread_scrolling_reason,
        overscroll_behavior, scroll_snap_data, touch_action,
    };
    pub mod scrollbar;
}
pub mod layers {
    pub use compositor_values::scroll_hit_test_rect;
    pub mod content_layer_client;
    pub mod layer;
    pub mod layer_list_iterator;
    pub mod painted_scrollbar_layer;
    pub mod picture_layer;
    pub mod recording_source;
    pub mod scrollbar_layer_base;
    pub mod solid_color_layer;
    pub mod solid_color_scrollbar_layer;
    pub mod surface_layer;
    pub mod touch_action_region;
}

// Module paths of the shared cc value roots under which the moved
// translations name them (the compositor keeps the same paths). Aliases only.
pub mod base {
    pub use crate::{invalidation_region, math_util, protected_sequence_synchronizer};
    pub use compositor_tree::region;
}
pub mod debug {
    pub use crate::layer_tree_debug_state;
}
pub mod trees {
    pub use crate::{
        commit_state, damage_reason, draw_property_utils, effect_node, layer_tree_settings,
        property_ids, property_tree, scroll_node, viewport_property_ids,
    };
    pub use compositor_tree::{clip_node, sticky_position_constraint, transform_node};
}
