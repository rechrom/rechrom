//! Blink core/html/canvas and core/offscreencanvas. The element arbitrates
//! context creation, owns its selected context and publishes immutable frames.
//! Context implementations and their drawing backends live above this crate.
#![allow(non_snake_case)]

pub mod canvas_context_creation_attributes_core;
pub mod canvas_exception;
pub mod canvas_rendering_context;
mod draw_element_geometry;
pub mod drawn_element_order;
pub mod html_canvas_element;
pub mod offscreen_canvas;
pub mod offscreen_canvas_placeholder;

pub use canvas_context_creation_attributes_core::{
    CanvasContextCreationAttributesCore, CanvasPowerPreference,
};
pub use canvas_exception::CanvasException;
pub use canvas_record::{
    child_paint_record, CanvasChildPaintRecord, CanvasChildRecordPublication, CanvasDocumentIdentity,
    CanvasRecord, CanvasRecordReadLease, PublishedCanvasChildRecord,
};
pub use canvas_rendering_context::{
    CanvasContextFactory, CanvasContextHandle, CanvasContextType, CanvasPaintResource,
    CanvasPixelSnapshot, CanvasRenderingContext,
};
pub use draw_element_geometry::{DrawElementImageError, DrawElementImageGeometryHost};
pub use drawn_element_order::{CanvasDrawnElementOrder, CanvasElementIdentity};
pub use html_canvas_element::{HTMLCanvasElementState, ParseCanvasDimension};
