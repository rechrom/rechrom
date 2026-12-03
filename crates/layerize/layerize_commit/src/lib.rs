//! Commit vocabulary shared by the main (Layerize) and impl (compositor)
//! halves: the values that cross ProxyMain::BeginMainFrame ->
//! ProxyImpl::NotifyReadyToCommitOnImpl and the protected-sequence contract
//! under which LayerTreeHostImpl::FinishCommit reads main-thread state.
//! Nothing here names Blink compositing types.
//!
//! The main cc layer tree and the main LayerTreeHost live in
//! `layerize_layer_tree`, above this crate. FinishCommit reads them only
//! through `main_layer_tree` (the main layer list of ThreadUnsafeCommitState,
//! Layer::CreateLayerImpl and Layer::PushPropertiesTo, as
//! cc/trees/tree_synchronizer.cc:66-100,155-169 calls them), which
//! ProtectedCommitLease lends inside the protected sequence.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
#[cfg(test)]
use layout_base as _;

/// cc value modules under their Chromium-relative paths (cc/input
/// Scrollbar, cc/layers values, aliases of the cc shared roots).
pub mod cc;
/// The cc main-side commit plumbing: the cc::Proxy the main LayerTreeHost
/// holds, the ProxyMain state it posts to and the PAC scroll callbacks.
pub mod runtime;
/// The boundary-6 main-layer tree FinishCommit reads
/// (cc/trees/tree_synchronizer.cc).
pub mod main_layer_tree;

// ui/gfx/color_space.h:61-436 (gfx::ColorSpace) moved to the cc value root.
pub use compositor_values::color_space;
// cc/animation/animation_host.h: the one AnimationHost class serving the
// main and the impl instance.
pub mod animation_host;
pub mod commit_state;
pub mod completion_event;
pub mod geometry;
pub mod layer_impl_factory;
pub mod layer_tree_debug_state;
pub mod layer_tree_settings;
pub mod invalidation_region;
pub mod draw_property_utils;
pub mod layer_value_backend;
pub mod layerize_error;
pub mod main_callbacks;
pub mod main_effects;
pub mod mutator_host;
pub mod paint_holding;
pub mod property_tree;
pub mod property_tree_services;
pub mod property_types;
pub mod paint;
pub mod protected_sequence_synchronizer;
pub mod proxy;
pub mod push_properties;
// cc/base/rtree and the Skia region backend moved with cc/paint.
pub use cc_paint::{rtree, skia_region};
pub mod scroll_elasticity;
pub mod scroll_elasticity_utils;
pub mod scroll_node;
pub mod skia_filters;
pub mod swap_promise;
pub mod ui_resource;
// cc/trees/presentation_time_callback_buffer.h:45-48 callback types.
pub mod presentation_time_callback;
// gfx::Transform lives in the cc shared root (both halves name it).
pub use compositor_values::transform;
pub mod values;
pub mod view_transition_request;
pub mod viz_metadata;

// cc value modules translated in the shared model packages. The impl half
// names them from their roots; the Page names the few below that its main
// effects and commit data carry. The rest are crate-local paths of the main
// translations.
// Source: cc/base/{math_util,synced_property}.h; cc/trees/{clip_node,
//         effect_node,transform_node,property_ids,viewport_property_ids,
//         target_property,damage_reason,property_animation_state,
//         compositor_commit_data,scroll_source_type}.h;
//         cc/input/{scroll_snap_data,overscroll_behavior,
//         main_thread_scrolling_reason}.h.
pub use compositor_animation::property_animation_state;

/// KeyframeModel installs and removals the Page applies to its main
/// AnimationHost (Blink CompositorAnimation -> cc::Animation::
/// AddKeyframeModel on the main thread; cc/animation/keyframe_model.h:27-201,
/// ui/gfx/animation/keyframe/keyframed_animation_curve.h:142-404). They
/// reach the impl AnimationHost only
/// through PushPropertiesTo in the commit.
pub mod animation {
    pub use compositor_animation::compositor_mutation::PropertyAnimationMutation;
    pub use compositor_animation::keyframe_model::{
        CompositorAnimationCurve, Direction as AnimationDirection, FillMode as AnimationFillMode,
    };
    pub use compositor_animation::keyframed_animation_curve::{
        KeyframedFloatAnimationCurve, KeyframedTransformAnimationCurve,
        TimingFunction as AnimationTimingFunction,
    };
    pub use compositor_tree::target_property::Type as AnimationTargetProperty;
}
pub use compositor_values::{
    compositor_commit_data, input_types, scroll_snap_data, scroll_source_type,
};
pub use compositor_tree::damage_reason;
pub use compositor_values::{
    browser_controls_params, event_listener_properties, layer_selection_bound,
    main_thread_scrolling_reason, overscroll_behavior, page_scale_animation,
};
pub use compositor_tree::{
    clip_node, commit_types, effect_node, math_util, region_backend, property_ids, synced_property,
    target_property, transform_node, viewport_property_ids,
};


pub use commit_state::MainPropertyTrees;

// Shared cc/gfx values named by cc/paint on the main thread.
// Source: cc/paint/scroll_offset_map.h:14 (ScrollOffsetMap);
//         ui/gfx/display_color_spaces.h:36-44 (ContentColorUsage).
pub use compositor_values::surface_id::ContentColorUsage;
pub use compositor_values::prioritized_tile::ScrollOffsetMap;

// The push targets of the main cc::Layer classes, by the Chromium module of
// the Layer class whose PushPropertiesTo calls them, with the cc/layers and
// cc/input values both halves name. The main Layer classes themselves live
// in `layerize_layer_tree`.
// Source: cc/layers/layer.h:63-80,759; cc/trees/tree_synchronizer.cc:155-169.
pub mod layers {
    pub use crate::cc::input::scrollbar;
    pub use crate::cc::layers::{scroll_hit_test_rect, touch_action_region};
    pub mod layer {
        pub use crate::push_properties::{
            Invalidation, LayerDebugInfo, MainLayerImpl, MainLayerImplTree, MainLayerPushTarget,
        };
    }
    pub mod picture_layer {
        pub use crate::push_properties::PictureLayerImplTarget;
    }
    pub mod scrollbar_layer_base {
        pub use crate::push_properties::ScrollbarLayerImplTarget;
    }
    pub mod painted_scrollbar_layer {
        pub use crate::push_properties::PaintedScrollbarLayerImplTarget;
    }
    pub mod solid_color_scrollbar_layer {
        pub use crate::push_properties::SolidColorScrollbarLayerImplTarget;
    }
    pub mod surface_layer {
        pub use crate::push_properties::SurfaceLayerImplTarget;
    }
}
