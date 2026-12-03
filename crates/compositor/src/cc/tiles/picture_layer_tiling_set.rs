pub use compositor_tile::picture_layer_tiling_set::*;
// The concrete cc class: the compositor family is its one instantiation.
// C2: the class moves down with its type parameter removed.
pub type PictureLayerTilingSet<B = crate::CompositorTypes> = compositor_tile::picture_layer_tiling_set::PictureLayerTilingSet<B>;
