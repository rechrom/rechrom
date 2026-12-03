pub use compositor_tile::tiling_set_eviction_queue::*;
// The concrete cc class: the compositor family is its one instantiation.
// C2: the class moves down with its type parameter removed.
pub type TilingSetEvictionQueue<B = crate::CompositorTypes> = compositor_tile::tiling_set_eviction_queue::TilingSetEvictionQueue<B>;
