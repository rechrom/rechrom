pub use compositor_tile::eviction_tile_priority_queue::*;
// The concrete cc class: the compositor family is its one instantiation.
// C2: the class moves down with its type parameter removed.
pub type EvictionTilePriorityQueue<B = crate::CompositorTypes> = compositor_tile::eviction_tile_priority_queue::EvictionTilePriorityQueue<B>;
