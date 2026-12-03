//! The property-tree filter facet of the Skia value backend. The region,
//! rounded-rect and path values and the Skia path operations Blink's
//! PaintChunksToCcLayer / clip conversion delegate to Skia are cc/paint's
//! `RecordSkiaBackend` (cc_paint root); this adds the cc::FilterOperations
//! value of the property trees. The compositor's `SkiaValueBackend` adds
//! only the impl-side filter bounds (render surface, occlusion, damage).
//!
//! The main half names the one backend, `cc_paint::skia_region::SkRegion`,
//! directly and never these traits.
//! Kept: impl family (compositor plan). The compositor's
//! `CpuCompositorTypes<R>` is still generic over its Skia value backend and
//! bounds `R` by them (`CommitFamily<R>`); the one impl is `SkRegion`.
use super::layer_value_backend::DrawFilters;
pub use cc_paint::skia_backend::RecordSkiaBackend;

/// Pure Skia-owned value types only. Policy/owner algorithms are forbidden in
/// this capability.
pub trait MainSkiaBackend: RecordSkiaBackend {
    type Filters: DrawFilters + Send + Sync + 'static;
}

/// cc/paint's backend with the cc::FilterOperations filter value.
pub trait PaintSkiaBackend:
    MainSkiaBackend<Filters = paint_artifact::cc::paint::filter_operations::FilterOperations>
{
}
impl<R> PaintSkiaBackend for R where
    R: MainSkiaBackend<Filters = paint_artifact::cc::paint::filter_operations::FilterOperations>
{
}

// The production backend (the value type is cc_paint's).
impl MainSkiaBackend for cc_paint::skia_region::SkRegion {
    type Filters = paint_artifact::cc::paint::filter_operations::FilterOperations;
}
