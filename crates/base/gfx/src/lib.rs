//! ui/gfx values named by cc, Viz, the display renderer and the raster
//! service: geometry (ui/gfx/geometry), the gfx::Transform facets, the
//! colour-space values (ui/gfx/color_space.h), gfx::OverlayTransform, the
//! SkColor4f value and base::UnguessableToken. Chromium's
//! components/viz/common, components/viz/service and cc all depend on
//! //ui/gfx, so these values sit below every one of them and name no cc
//! package. The cc shared roots re-export them under their old paths
//! (`scroll_snap::geometry`, `compositor_tree::geometry`,
//! `compositor_values::{color4f, color_space, ...}`).

#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

/// ui/gfx/geometry: Rect, RectF, Size, Point, Vector2d, QuadF, RRectF, the
/// gfx::Transform and AxisTransform2d facets and their free functions.
pub mod geometry;
/// The gfx::Transform property-tree facets (PropertyTransform,
/// PropertyTreeTransform).
pub mod transform;
/// ui/gfx/geometry/axis_transform2d.h.
pub mod axis_transform2d;
/// third_party/skia/include/core/SkColor.h SkColor4f.
pub mod color4f;
/// ui/gfx/color_space.h.
pub mod color_space;
/// ui/gfx/overlay_transform.h.
pub mod overlay_transform;
/// base/unguessable_token.h, carried by the gfx and viz values.
pub mod unguessable_token;

/// The ui/gfx geometry classes at the crate root, as Chromium names them
/// (`gfx::RectF`, `gfx::Transform`, ...). The `Transform` facet trait cc
/// code is generic over stays at `geometry::Transform`.
pub use geometry::{
    point_conversions, size_conversions, LineF, OutsetsF, Point, PointF, QuadF, Rect, RectF,
    ScalePoint, ScalePointUniform, ScaleSize, ScaleSizeUniform, ScaleToCeiledPoint,
    ScaleToCeiledPointUniform, ScaleToCeiledSize, ScaleToCeiledSizeUniform,
    ScaleToEnclosedRect, ScaleToFlooredPoint, ScaleToFlooredPointUniform, ScaleToFlooredSize,
    ScaleToFlooredSizeUniform, ScaleToRoundedPoint, ScaleToRoundedPointUniform,
    ScaleToRoundedSize, ScaleToRoundedSizeUniform, Size, SizeF, ToEnclosingRect,
    ToRoundedSize, ToRoundedVector2d, TransposeSize, Vector2d, Vector2dF,
};
pub use geometry::transform::Transform;
