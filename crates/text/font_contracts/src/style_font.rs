//! Layout binds fonts after cascade. A computed style borrows only what it
//! needs for used values, independently of the font cache and the shaper.
use crate::description::{FontDescription, FontMetrics};
use foundation::{Member, Traceable};
use std::any::Any;

/// One retained layout-heap edge. The installing layout implementation may
/// recover its own binding type for shaping. Style only uses this interface.
pub trait IStyleFont: Traceable + Any {
    fn GetFontDescription(&self) -> &FontDescription;
    /// The primary face owns one stable metrics record. Its identity, not
    /// just its numeric values, distinguishes faces during invalidation.
    fn PrimaryMetrics(&self) -> Option<&FontMetrics>;
    fn ZeroWidth(&self) -> Option<f32>;
    fn IdeographicInlineSize(&self) -> Option<f32>;
    fn HasGlyph(&self, character: u32) -> bool;
    /// Re-select an adjusted layout font, e.g. for a text-combine wrapper.
    fn WithDescription(&self, description: FontDescription) -> Member<dyn IStyleFont>;
}

impl PartialEq for dyn IStyleFont {
    fn eq(&self, other: &Self) -> bool {
        self.PrimaryMetrics().map(std::ptr::from_ref)
            == other.PrimaryMetrics().map(std::ptr::from_ref)
            && self.GetFontDescription() == other.GetFontDescription()
    }
}
