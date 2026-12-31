#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

//! Identities and live frame data shared by Viz submission and aggregation.
//! A reader borrows a frame for one operation. The Surface keeps ownership.
mod error;
mod frame;
pub mod frame_sink_id;
mod identity;
pub mod local_surface_id;
pub mod surface_id;
pub mod surface_info;
pub mod surface_range;

pub use error::{FrameValidationError, VizError};
pub use frame::FrameData;
pub use frame_sink_id::FrameSinkId;
use gfx::geometry::Rect;
pub use identity::{CoreId, CoreIdFromRuntime, CoreRangeFromRuntime, RuntimeIdFromCore};
pub use local_surface_id::{EmbedToken, LocalSurfaceId};
pub use surface_id::SurfaceId as CoreSurfaceId;
pub use surface_info::SurfaceInfo;
pub use surface_range::SurfaceRange;
use viz_common::{draw_quad::RenderPassId, returned_resource::RasterReturnedResource};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SurfaceId(pub u64);

pub struct FrameSubmission {
    pub submission: u64,
    pub returned_resources: Vec<RasterReturnedResource>,
}

/// The read side of an installed Surface engine. A lookup for a range may
/// choose a fallback. Only the caller that owns a draw may retire damage.
// Kept: SurfaceManager and DisplayDamageTracker embedder read boundary, impl in surface_store.
pub trait SurfaceSource {
    fn ActiveFrame(&self, id: CoreSurfaceId) -> Option<&FrameData>;
    /// The activation graph also holds references beyond the submitted ranges.
    fn ActiveReferences(&self, id: CoreSurfaceId) -> &[CoreSurfaceId];
    fn LatestInFlight(&self, range: &SurfaceRange) -> Option<CoreSurfaceId>;
    fn Damage(&self, id: CoreSurfaceId, pass: RenderPassId, fallback: Rect) -> Rect;
    fn IsDamageContinuous(&self, id: CoreSurfaceId) -> bool;
}
