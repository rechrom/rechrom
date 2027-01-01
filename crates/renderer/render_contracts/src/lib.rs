//! Implement a display stage or a drawing backend without linking any defaults.
#![allow(non_snake_case)]

mod alpha;
mod backend;
mod engines;
mod geometry;
mod output;
mod planning;
mod settings;

pub use alpha::RenderPassAlphaType;
pub use backend::{RenderPassRequirements, RendererBackend};
pub use engines::{
    IDirectRendererEngine, IOcclusionEngine, IQuadOrderEngine, IRendererEngine, OcclusionCullStats,
    QuadSink,
};
pub use geometry::{expanded_rect, shared, ShouldApplyRoundedCorner};
pub use output::{HostPixelStorage, PixelFormat, PixelStorage, PixelTarget, RenderUpdate};
pub use planning::{IRenderPassPlanningEngine, PassDamage};
pub use settings::{DebugRendererSettings, OcclusionCullerSettings, RendererSettings};
