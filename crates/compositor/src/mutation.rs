//! The values of `CompositorEngine::Apply`: every outside input of the impl
//! half that is not a ProxyMain task or a BeginFrame. Each
//! `CompositorMutation` variant cites the Chromium call it stands for.

pub use crate::engine::{CompositorFrameTimingDetails, CompositorMutation};
