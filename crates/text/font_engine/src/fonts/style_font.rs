//! The same GC-managed Font used by shaping supplies the style metrics.
use super::font::Font;
use font_contracts::description::{FontDescription, FontMetrics};
use font_contracts::IStyleFont;
use foundation::{MakeGarbageCollected, Member};

impl IStyleFont for Font {
    fn GetFontDescription(&self) -> &FontDescription {
        Font::GetFontDescription(self)
    }

    fn PrimaryMetrics(&self) -> Option<&FontMetrics> {
        Some(unsafe { self.PrimaryFont().as_ref()? }.GetFontMetrics())
    }

    fn ZeroWidth(&self) -> Option<f32> {
        let face = unsafe { self.PrimaryFontWithDigitZero().as_ref()? };
        Some(face.GetFontMetrics().ZeroWidth())
    }

    fn IdeographicInlineSize(&self) -> Option<f32> {
        *unsafe { self.PrimaryFontWithCjkWater().as_ref()? }.IdeographicInlineSize()
    }

    fn HasGlyph(&self, character: u32) -> bool {
        unsafe { self.PrimaryFont().as_ref() }
            .is_some_and(|face| face.GlyphForCharacter(character) != 0)
    }

    fn WithDescription(&self, description: FontDescription) -> Member<dyn IStyleFont> {
        let adjusted = Font::new_with_selector(description, self.GetFontSelector());
        Member::from_ptr(MakeGarbageCollected(adjusted))
    }
}
