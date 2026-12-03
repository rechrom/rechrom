//! cc/paint as commit vocabulary. The values live in the cc_paint root
//! (Chromium's separate cc/paint component); both halves name them through
//! this path. The main-side recording-source / picture-recorder facets stay
//! here. The PaintArtifact handoff (Blink paint) is named by `layerize_pac`,
//! never by this crate.

pub use cc_paint::*;

mod picture;
pub use picture::*;
