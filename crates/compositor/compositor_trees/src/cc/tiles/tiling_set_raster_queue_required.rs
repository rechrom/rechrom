pub use compositor_tile::tiling_set_raster_queue_required::*;
// The concrete cc class: the compositor family is its one instantiation.
// C2: the class moves down with its type parameter removed.
pub type TilingSetRasterQueueRequired<B = crate::CompositorTypes> = compositor_tile::tiling_set_raster_queue_required::TilingSetRasterQueueRequired<B>;
