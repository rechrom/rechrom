//! Main-thread cc translations (cc/layers Layer side). The cc value modules
//! they name (cc/base, cc/debug, cc/input, cc/trees) are the commit
//! vocabulary's, aliased at the same paths.

pub use layerize_commit::cc::{base, debug, input, trees};

pub mod layers {
    pub use layerize_commit::cc::layers::{scroll_hit_test_rect, touch_action_region};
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
}
