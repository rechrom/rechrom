pub use compositor_tile::tiling_set_raster_queue_all::*;
// The concrete cc class: the compositor family is its one instantiation.
// C2: the class moves down with its type parameter removed.
pub type TilingSetRasterQueueAll<B = crate::CompositorTypes> = compositor_tile::tiling_set_raster_queue_all::TilingSetRasterQueueAll<B>;
