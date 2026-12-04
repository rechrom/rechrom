//! `font_engine::mutation`: every outside input to `FontEngine::Apply`.
//!
//! Each `FontMutation` variant cites the Blink call it stands for
//! (third_party/blink/renderer/platform/fonts and core/css at Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). The embedding (browser's font
//! session, system font provider, document resources) builds these values.

/// The one input door's value. Browser and document resources send it.
pub use crate::engine::FontMutation;
/// A document @font-face rule (CSSFontFace in FontFaceCache). Document
/// resources build it.
pub use crate::engine::FontRule;
/// A rule's load state (FontFace::LoadStatusType). Document resources set it.
pub use crate::engine::FontFaceState;
/// Version of the platform font environment. The browser's font session
/// bumps it; every request and response carries it.
pub use crate::system_fonts::FontContextVersion;
/// A completed host system-font request. The system font provider builds it.
pub use crate::system_fonts::SystemFontResponse;
/// The answer half of a `SystemFontResponse`. The system font provider fills it.
pub use crate::system_fonts::SystemFontAnswer;
/// A decoded face supplied by the embedding (`SetFaces`, `FontRule`).
pub use crate::resolver::FontFace;
