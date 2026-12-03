pub use compositor_tile::tile::*;
// The concrete cc class: the compositor family is its one instantiation.
// C2: the class moves down with its type parameter removed.
pub type Tile<B = crate::CompositorTypes> = compositor_tile::tile::Tile<B>;
