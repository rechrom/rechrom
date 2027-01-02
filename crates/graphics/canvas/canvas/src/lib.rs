//! Full canvas facade. DOM can depend on canvas_element alone. Context
//! implementations are selected by factories at getContext time.
pub use ::canvas_element::*;
pub use ::canvas_2d::{
    canvas_2d, canvas_async_blob_creator, canvas_gradient, canvas_path, canvas_pattern,
    canvas_rendering_context_2d_state, canvas_style, draw_element_image, image_bitmap,
    image_bitmap_rendering_context, image_data, path_2d, path_builder, text_metrics,
};
