//! Manage display damage and render-pass resources across frames.
//! The caller chooses a backend, pass planner and quad walk for this lifetime.
#![allow(non_snake_case)]

mod engine;

pub use engine::DirectRendererEngine;
pub use quad_order::{IQuadOrderEngine, QuadOrderEngine, QuadSink};
pub use render_contracts::{IDirectRendererEngine, RendererBackend, RendererSettings};
pub use render_pass_planning::{IRenderPassPlanningEngine, PassDamage, RenderPassPlanningEngine};
