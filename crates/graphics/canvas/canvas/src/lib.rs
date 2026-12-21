//! Canvas side engine facade. Callers name only this crate; the internal
//! packages are `canvas_resource` (frame publication), `canvas_record`
//! (child paint records) and `canvas_2d` (core/html/canvas and
//! modules/canvas/canvas2d). See crates/graphics/canvas/README.md.
//!
//! Module paths (`canvas::canvas_2d`, `canvas::child_paint_record`,
//! `canvas::draw_element_image`, ...) and root re-exports are the ones the
//! single-package crate had. A leading `::` names the extern package where a
//! re-exported module shares its package's name.

pub use ::canvas_2d::{
    canvas_async_blob_creator, image_bitmap, image_bitmap_rendering_context, offscreen_canvas,
    offscreen_canvas_placeholder,
};
pub use ::canvas_2d::{
    canvas_2d, canvas_context_creation_attributes_core, canvas_exception, canvas_gradient, canvas_path,
    canvas_pattern, canvas_rendering_context, canvas_rendering_context_2d_state, canvas_style, image_data,
    text_metrics,
    draw_element_image, drawn_element_order, html_canvas_element, path_2d, path_builder,
};
pub use ::canvas_record::child_paint_record;
pub use ::canvas_record::{
    CanvasChildRecordPublication, CanvasDocumentIdentity, CanvasRecord, CanvasRecordReadLease,
    PublishedCanvasChildRecord,
};

pub use ::canvas_2d::{
    CanvasContextCreationAttributesCore, CanvasContextFactory, CanvasContextType, CanvasException,
    CanvasDrawnElementOrder, CanvasElementIdentity, CanvasPaintResource, CanvasPixelSnapshot,
    CanvasPowerPreference, CanvasRenderingContext, HTMLCanvasElementState, ParseCanvasDimension,
};
