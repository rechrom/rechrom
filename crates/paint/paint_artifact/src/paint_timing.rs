//! Neutral Paint observation output. Candidate selection, navigation ownership
//! and presentation queues belong to their timing owners above this boundary.
use crate::PaintRect;
#[derive(Clone, Debug, PartialEq)]
pub struct TextPaintObservation {
    pub node_id: u64,
    pub layout_object_identity: u64,
    pub frame_visual_rect: PaintRect,
    pub local_root_visual_rect: PaintRect,
    pub color_is_fully_transparent: bool,
    pub has_text_shadow: bool,
    pub has_text_stroke: bool,
    pub ignore_depth: i32,
    pub document_element_is_invisible: bool,
}

/// ImagePainter::PaintIntoRect's PaintTimingDetector::NotifyImagePaint
/// (image_painter.cc, image_paint_timing_detector.cc RecordImage): the
/// painted image's LayoutObject and node, its visual rect mapped into the
/// paint timing root, its intrinsic size (ImageRecordsManager's size
/// downscaling) and the resource it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct ImagePaintObservation {
    pub node_id: u64,
    pub layout_object_identity: u64,
    pub resource_id: u64,
    pub local_root_visual_rect: PaintRect,
    pub intrinsic_width: f64,
    pub intrinsic_height: f64,
    pub ignore_depth: i32,
    pub document_element_is_invisible: bool,
}
