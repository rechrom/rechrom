use std::sync::Arc;

use crate::paint_property_tree::{ClipPaintPropertyNode, TransformPaintPropertyNode};

#[derive(Clone, Debug, PartialEq)]
pub enum PaintCompositorViewportMode {
    SingleLayoutViewport,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaintCompositorViewport {
    pub mode: PaintCompositorViewportMode,
    pub viewport_clip: Arc<ClipPaintPropertyNode>,
    pub overscroll_elasticity_transform: Arc<TransformPaintPropertyNode>,
    pub page_scale: Arc<TransformPaintPropertyNode>,
    pub visual_scroll_translation: Arc<TransformPaintPropertyNode>,
    pub layout_scroll_translation: Option<Arc<TransformPaintPropertyNode>>,
    pub scroll_translation_nodes: Vec<Arc<TransformPaintPropertyNode>>,
}

/// VisualViewport's source-owned constructor identity and scalar state. These
/// values do not expose its owner or Paint's derived property-node storage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintVisualViewportState {
    pub unique_id: u64,
    pub main_frame_clips_content: bool,
    /// Top of the visible viewport in unscaled widget coordinates.
    pub origin_y: i32,
    /// Extra output below the layout viewport, excluding any keyboard.
    pub bottom_inset: i32,
    pub scale: f32,
    pub offset: gfx::Vector2dF,
    pub size: gfx::Size,
    pub contents_size: gfx::Size,
    pub maximum_scroll_offset: gfx::Vector2dF,
}
