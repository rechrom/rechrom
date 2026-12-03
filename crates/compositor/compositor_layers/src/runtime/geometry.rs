//! The external gfx transform value. The value type and its methods
//! (InverseOrIdentity, MapRectInt, MapPoint3D, ApplyMaskFilterInfo,
//! IsIdentity) live in compositor_values::transform, re-exported by
//! layerize_commit::transform, because the commit vocabulary names it in both
//! halves.
pub use layerize_commit::transform::{RoundedRectTransformBackend, Transform};
