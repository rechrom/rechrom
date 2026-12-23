// Translation status: complete
// Copyright 2018 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/trees/render_frame_metadata.h:1-159;
//         cc/trees/render_frame_metadata.cc:1-24.
use compositor_draw::Color4f;
use compositor_tree::geometry::SizeF;
use compositor_tree::geometry::{PointF, Size};
// Source dependency: components/viz/common/vertical_scroll_direction.h:13.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VerticalScrollDirection {
    #[default]
    kNull,
    kDown,
    kUp,
}
// Source: cc/trees/render_frame_metadata.h:26-46.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DelegatedInkBrowserMetadata {
    pub delegated_ink_is_hovering: bool,
}
impl DelegatedInkBrowserMetadata {
    pub fn new(hovering: bool) -> Self {
        Self {
            delegated_ink_is_hovering: hovering,
        }
    }
}
// Source: cc/trees/render_frame_metadata.h:49-155.
// Mobile values stay at their defaults for top-only controls. A shared
// shape lets embedders select the policy per widget on any host.
#[derive(Clone)]
pub struct RenderFrameMetadata {
    // Source: cc/trees/render_frame_metadata.h:63.
    pub is_scroll_offset_at_top: bool,
    // Source: cc/trees/render_frame_metadata.h:68.
    pub root_background_color: Color4f,
    // Source: cc/trees/render_frame_metadata.h:71.
    pub root_scroll_offset: Option<PointF>,
    // Source: cc/trees/render_frame_metadata.h:12.
    pub selection: crate::cc::trees::layer_tree_impl::services::Selection<crate::runtime::metadata::SelectionBound>,
    // Source: cc/trees/render_frame_metadata.h:82.
    pub is_mobile_optimized: bool,
    // Source: cc/trees/render_frame_metadata.h:89.
    pub delegated_ink_metadata: Option<DelegatedInkBrowserMetadata>,
    // Source: cc/trees/render_frame_metadata.h:92.
    pub device_scale_factor: f32,
    // Source: cc/trees/render_frame_metadata.h:96.
    pub viewport_size_in_pixels: Size,
    // Source: cc/trees/render_frame_metadata.h:13.
    pub local_surface_id: Option<crate::runtime::types::LocalSurfaceId>,
    // Source: cc/trees/render_frame_metadata.h:102.
    pub page_scale_factor: f32,
    // Source: cc/trees/render_frame_metadata.h:104.
    pub external_page_scale_factor: f32,
    // Source: cc/trees/render_frame_metadata.h:108.
    pub top_controls_height: f32,
    // Source: cc/trees/render_frame_metadata.h:109.
    pub top_controls_shown_ratio: f32,
    // Source: cc/trees/render_frame_metadata.h:116.
    pub new_vertical_scroll_direction: VerticalScrollDirection,
    // Source: cc/trees/render_frame_metadata.h:123.
    pub primary_main_frame_item_sequence_number: i64,
    // Source: cc/trees/render_frame_metadata.h:14.
    pub tracked_element_rects: crate::runtime::metadata::TrackedElementRects,
    // Source: cc/trees/render_frame_metadata.h:132.
    pub bottom_controls_height: f32,
    // Source: cc/trees/render_frame_metadata.h:133.
    pub bottom_controls_shown_ratio: f32,
    // Source: cc/trees/render_frame_metadata.h:137.
    pub top_controls_min_height_offset: f32,
    // Source: cc/trees/render_frame_metadata.h:138.
    pub bottom_controls_min_height_offset: f32,
    // Source: cc/trees/render_frame_metadata.h:142.
    pub min_page_scale_factor: f32,
    // Source: cc/trees/render_frame_metadata.h:143.
    pub max_page_scale_factor: f32,
    // Source: cc/trees/render_frame_metadata.h:144.
    pub root_overflow_y_hidden: bool,
    // Source: cc/trees/render_frame_metadata.h:146.
    pub scrollable_viewport_size: SizeF,
    // Source: cc/trees/render_frame_metadata.h:147.
    pub root_layer_size: SizeF,
    // Source: cc/trees/render_frame_metadata.h:151.
    pub has_transparent_background: bool,
    // Source: cc/trees/render_frame_metadata.h:153.
    pub has_offset_tag: bool,
}
impl RenderFrameMetadata {
    // Source: cc/trees/render_frame_metadata.h:122.
    pub const kInvalidItemSequenceNumber: i64 = -1;
}
// Source: cc/trees/render_frame_metadata.cc:11.
impl Default for RenderFrameMetadata {
    fn default() -> Self {
        Self {
            is_scroll_offset_at_top: true,
            root_background_color: Color4f {
                red: 1.0,
                green: 1.0,
                blue: 1.0,
                alpha: 1.0,
            },
            root_scroll_offset: None,
            selection: Default::default(),
            is_mobile_optimized: false,
            delegated_ink_metadata: None,
            device_scale_factor: 1.0,
            viewport_size_in_pixels: Size::default(),
            local_surface_id: None,
            page_scale_factor: 1.0,
            external_page_scale_factor: 1.0,
            top_controls_height: 0.0,
            top_controls_shown_ratio: 0.0,
            new_vertical_scroll_direction: VerticalScrollDirection::kNull,
            primary_main_frame_item_sequence_number: Self::kInvalidItemSequenceNumber,
            tracked_element_rects: crate::runtime::metadata::TrackedElementRects::default(),
            bottom_controls_height: 0.0,
            bottom_controls_shown_ratio: 0.0,
            top_controls_min_height_offset: 0.0,
            bottom_controls_min_height_offset: 0.0,
            min_page_scale_factor: 0.0,
            max_page_scale_factor: 0.0,
            root_overflow_y_hidden: false,
            scrollable_viewport_size: SizeF::default(),
            root_layer_size: SizeF::default(),
            has_transparent_background: false,
            has_offset_tag: false,
        }
    }
}
impl PartialEq for RenderFrameMetadata {
    fn eq(&self, other: &Self) -> bool {
        let equal = true;
        let equal = equal && self.root_scroll_offset == other.root_scroll_offset;
        let equal = equal && self.root_background_color == other.root_background_color;
        let equal = equal && self.is_scroll_offset_at_top == other.is_scroll_offset_at_top;
        let equal = equal && self.selection == other.selection;
        let equal = equal && self.is_mobile_optimized == other.is_mobile_optimized;
        let equal = equal && self.delegated_ink_metadata == other.delegated_ink_metadata;
        let equal = equal && self.device_scale_factor == other.device_scale_factor;
        let equal = equal && self.viewport_size_in_pixels == other.viewport_size_in_pixels;
        let equal = equal && self.page_scale_factor == other.page_scale_factor;
        let equal = equal && self.external_page_scale_factor == other.external_page_scale_factor;
        let equal = equal && self.top_controls_height == other.top_controls_height;
        let equal = equal && self.top_controls_shown_ratio == other.top_controls_shown_ratio;
        let equal = equal && self.bottom_controls_height == other.bottom_controls_height;
        let equal = equal && self.bottom_controls_shown_ratio == other.bottom_controls_shown_ratio;
        let equal =
            equal && self.top_controls_min_height_offset == other.top_controls_min_height_offset;
        let equal = equal
            && self.bottom_controls_min_height_offset == other.bottom_controls_min_height_offset;
        let equal = equal && self.min_page_scale_factor == other.min_page_scale_factor;
        let equal = equal && self.max_page_scale_factor == other.max_page_scale_factor;
        let equal = equal && self.root_overflow_y_hidden == other.root_overflow_y_hidden;
        let equal = equal && self.scrollable_viewport_size == other.scrollable_viewport_size;
        let equal = equal && self.root_layer_size == other.root_layer_size;
        let equal = equal && self.has_transparent_background == other.has_transparent_background;
        let equal = equal && self.tracked_element_rects == other.tracked_element_rects;
        let equal = equal && self.local_surface_id == other.local_surface_id;
        let equal =
            equal && self.new_vertical_scroll_direction == other.new_vertical_scroll_direction;
        let equal = equal
            && self.primary_main_frame_item_sequence_number
                == other.primary_main_frame_item_sequence_number;
        // Source deliberately omits has_offset_tag from equality.
        equal
    }
    // Source: cc/trees/render_frame_metadata.cc:60-62.
    fn ne(&self, other: &Self) -> bool {
        !self.eq(other)
    }
}
