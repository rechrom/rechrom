//! cc/base: MathUtil, Region over the SkRegion value capability and the
//! subnormal-float scope. Chromium's components/viz/service (surface
//! aggregation, the direct and software renderers) depends on //cc/base for
//! exactly these (surface_aggregator.cc, direct_renderer.cc, draw_polygon.cc,
//! overlay_processor/occlusion culling and software_renderer.cc include
//! "cc/base/math_util.h" / "cc/base/region.h"), so this is the one cc value
//! package Viz and the renderer may name. It names only the `gfx` value root;
//! `compositor_tree` re-exports its modules under their old paths.

#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

use gfx::geometry;

pub mod math_util;
pub mod region;
pub mod region_backend;
pub mod subnormal_float;
