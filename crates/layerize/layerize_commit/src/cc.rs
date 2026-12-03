//! cc value modules of the commit vocabulary under their Chromium-relative
//! paths: cc/input Scrollbar (the interface the main scrollbar layers
//! implement and the paint platform paints), the cc/layers values both
//! halves name, and aliases of the shared cc value roots. The main cc::Layer
//! tree lives in `layerize_layer_tree`; the impl half reaches it only
//! through `main_layer_tree`.

pub mod input {
    pub use compositor_values::{
        hit_test_opaqueness, layer_selection_bound, main_thread_scrolling_reason,
        overscroll_behavior, scroll_snap_data, touch_action,
    };
    pub mod scrollbar;
}
pub mod layers {
    pub use compositor_values::scroll_hit_test_rect;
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
