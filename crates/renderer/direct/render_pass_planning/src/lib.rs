//! Plan CPU backing sizes and partial redraws for Viz display passes.
#![allow(non_snake_case)]
mod engine;

pub use engine::RenderPassPlanningEngine;
pub use render_contracts::{IRenderPassPlanningEngine, PassDamage};
