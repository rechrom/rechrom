pub use compositor_tile::raster_tile_priority_queue_all::*;
// The concrete cc class: the compositor family is its one instantiation.
// C2: the class moves down with its type parameter removed.
pub type RasterTilePriorityQueueAll<B = crate::CompositorTypes> = compositor_tile::raster_tile_priority_queue_all::RasterTilePriorityQueueAll<B>;
