#![feature(allocator_api)]
#![allow(non_snake_case)]

//! PaintPropertyTreeBuilder and its per-visit slot writer.
pub mod background;
pub mod border;
pub mod engine;
pub mod grid;
pub mod nine_piece;
pub mod order;
pub mod reasons;
pub mod shader;

mod clip;
mod geometry;
mod imports;
mod mask;
mod tree;
mod writer;

pub use clip::*;
pub use engine::{
    ChildTransformContext, IPaintPropertyTreeBuilder, PaintPropertyTreeBuilder, PaintPropertyUpdate,
};
pub use geometry::*;
use imports::*;
pub use mask::*;
use order::ClassifyFragmentPaintLayer;
pub use tree::*;
pub use writer::PropertyWriter;
