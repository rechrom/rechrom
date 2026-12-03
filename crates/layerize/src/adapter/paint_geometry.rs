//! Module path of Paint's GeometryMapper traits (paint_artifact owns the
//! GeometryMapper and its node/context traits). Alias only; the compositor
//! side's MaskGeometryMapper, ChunkGeometryMapper and PaintChunkView traits
//! are gone (the code reads Paint's concrete nodes and mapper directly).
pub use paint_artifact::geometry_mapper_source::traits::*;
pub use ::paint::artifact::RasterEffectOutset;
