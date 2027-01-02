//! Canvas2D and bitmaprenderer context implementations and drawing operations.
#![allow(non_snake_case)]

pub mod canvas_2d;
pub mod canvas_async_blob_creator;
pub mod canvas_gradient;
pub mod canvas_pattern;
pub mod canvas_rendering_context_2d_state;
pub mod canvas_style;
pub mod image_bitmap;
pub mod image_bitmap_rendering_context;
pub mod image_data;
pub mod text_metrics;
pub mod canvas_path;
pub mod draw_element_image;
pub mod path_2d;
pub mod path_builder;

use canvas_element::{
    canvas_exception, CanvasContextCreationAttributesCore, CanvasContextFactory, CanvasContextType,
    CanvasElementIdentity, CanvasException, CanvasPixelSnapshot, CanvasRecord, CanvasRenderingContext,
    PublishedCanvasChildRecord,
};
