//! Assemble the display renderer from an overdraw service and a direct renderer.
//! The display supplies the backend and retains the returned target.
#![allow(non_snake_case)]

mod engine;

pub use direct_renderer::{
    DirectRendererEngine, IDirectRendererEngine, IQuadOrderEngine, IRenderPassPlanningEngine,
    PassDamage, QuadOrderEngine, QuadSink, RenderPassPlanningEngine,
};
pub use engine::RendererEngine;
pub use occlusion::{IOcclusionEngine, OcclusionCullStats, OcclusionEngine};
pub use render_contracts::{
    HostPixelStorage, IRendererEngine, OcclusionCullerSettings, PixelFormat, PixelStorage, PixelTarget,
    RenderPassAlphaType,
    RenderPassRequirements, RenderUpdate, RendererBackend, RendererSettings,
    ShouldApplyRoundedCorner,
};
