//! HTMLCanvasElement context ownership (Blink core/html/canvas) and the
//! Canvas2D context and drawElementImage recorder (modules/canvas/canvas2d).
#![allow(non_snake_case)]

pub mod canvas_2d;
pub mod canvas_async_blob_creator;
pub mod canvas_exception;
pub mod canvas_gradient;
pub mod canvas_pattern;
pub mod canvas_rendering_context_2d_state;
pub mod canvas_style;
pub mod image_bitmap;
pub mod image_bitmap_rendering_context;
pub mod image_data;
pub mod offscreen_canvas;
pub mod offscreen_canvas_placeholder;
pub mod text_metrics;
pub mod canvas_path;
pub mod canvas_context_creation_attributes_core;
pub mod canvas_rendering_context;
pub mod draw_element_image;
pub mod drawn_element_order;
pub mod html_canvas_element;
pub mod path_2d;
pub mod path_builder;
pub use canvas_record::{CanvasRecord, PublishedCanvasChildRecord};
pub use canvas_exception::CanvasException;
pub use drawn_element_order::{CanvasDrawnElementOrder, CanvasElementIdentity};

pub use canvas_context_creation_attributes_core::{
    CanvasContextCreationAttributesCore, CanvasPowerPreference,
};
pub use canvas_rendering_context::{
    CanvasContextFactory, CanvasContextType, CanvasPaintResource, CanvasPixelSnapshot,
    CanvasRenderingContext,
};
pub use html_canvas_element::{HTMLCanvasElementState, ParseCanvasDimension};
