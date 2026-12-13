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
    canvas_2d, canvas_context_creation_attributes_core, canvas_path, canvas_rendering_context,
    draw_element_image, drawn_element_order, html_canvas_element, path_2d, path_builder,
};
pub use ::canvas_record::child_paint_record;
pub use ::canvas_record::{
    CanvasChildRecordPublication, CanvasDocumentIdentity, CanvasRecord, CanvasRecordReadLease,
    PublishedCanvasChildRecord,
};

pub use ::canvas_2d::{
    CanvasContextCreationAttributesCore, CanvasContextFactory, CanvasContextType,
    CanvasDrawnElementOrder, CanvasElementIdentity, CanvasPaintResource, CanvasPixelSnapshot,
    CanvasPowerPreference, CanvasRenderingContext, HTMLCanvasElementState, ParseCanvasDimension,
};
