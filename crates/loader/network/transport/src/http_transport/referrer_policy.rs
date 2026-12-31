//! Shared platform-neutral referrer policy; request transport preserves its
//! original public path while DOM/CSSOM consume the same typed value.
pub use weborigin::referrer_policy::{IsSameOrigin, ReferrerPolicy};
