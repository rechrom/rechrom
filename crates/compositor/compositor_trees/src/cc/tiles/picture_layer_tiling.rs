pub use compositor_tile::picture_layer_tiling::*;
// The concrete cc class: the compositor family is its one instantiation.
// C2: the class moves down with its type parameter removed.
pub type PictureLayerTiling<B = crate::CompositorTypes> =
    compositor_tile::picture_layer_tiling::PictureLayerTiling<B>;
pub type PictureLayerTilingState<B = crate::CompositorTypes> =
    compositor_tile::picture_layer_tiling::PictureLayerTilingState<B>;
pub type TileMap<B = crate::CompositorTypes> = compositor_tile::picture_layer_tiling::TileMap<B>;
