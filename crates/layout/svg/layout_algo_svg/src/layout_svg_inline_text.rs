#![allow(non_snake_case)]

use layout_base::style_font::LayoutStyleFont as _;
use std::cell::Cell;
use std::ops::{Deref, DerefMut};

use font_engine::description::{Font, TextRenderingMode};
use foundation::{
    DowncastFrom, MakeGarbageCollected, Member, String as BlinkString, Traceable,
    Visitor, WritingMode,
};
use layout_base::internal::layout_font_resolver::{CurrentFontResolver, FontRequest};
use layout_base::internal::layout_input::WritingMode as InputWritingMode;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::layout_text::LayoutText;

// cpp: layoutng_svg/svg_layout_objects.cc:22-26
fn NormalizeSvgWhitespace(text: BlinkString) -> BlinkString {
    if text.IsNull() {
        return text;
    }
    if let Some(bytes) = text.Span8() {
        return BlinkString::from_latin1(
            &bytes
                .iter()
                .map(|byte| match byte {
                    b'\t' | b'\n' | b'\r' => b' ',
                    other => *other,
                })
                .collect::<Vec<_>>(),
        );
    }
    BlinkString::from_utf16(
        &text
            .Span16()
            .unwrap_or_default()
            .iter()
            .map(|unit| match unit {
                9 | 10 | 13 => 32,
                other => *other,
            })
            .collect::<Vec<_>>(),
    )
}

// cpp: layoutng_svg/svg_layout_objects.cc:28-39
fn PublicWritingMode(mode: WritingMode) -> InputWritingMode {
    mode.into()
}

// cpp: layoutng_svg/svg_layout_objects.cc:41-51
// cpp: layoutng_svg/layout_svg_inline_text.h:10-30
#[repr(C)]
pub struct LayoutSVGInlineText {
    text: LayoutText,
    scaling_factor: f32,
    scaled_font: Cell<Member<Font>>,
}

impl LayoutSVGInlineText {
    // cpp: layoutng_svg/svg_layout_objects.cc:145-146
    pub fn new(node: Option<layout_base::internal::layout_object_factory_set::DOMNode>, text: BlinkString) -> Self {
        let text = LayoutText::new(node, NormalizeSvgWhitespace(text));
        text.SetRuntimeClass(LayoutObjectClass::SvgInlineText);
        Self {
            text,
            scaling_factor: 1.0,
            scaled_font: Cell::new(Member::default()),
        }
    }

    // cpp: layoutng_svg/layout_svg_inline_text.h:15-18
    pub fn ScalingFactor(&self) -> f32 {
        self.scaling_factor
    }
    pub fn SvgScalingFactor(&self) -> f32 {
        self.scaling_factor
    }
    pub fn GetName(&self) -> &'static str {
        "LayoutSVGInlineText"
    }
    pub fn IsSVG(&self) -> bool {
        true
    }
    pub fn IsSVGInlineText(&self) -> bool {
        true
    }

    // cpp: layoutng_svg/svg_layout_objects.cc:153-157
    pub fn ScaledFont(&self) -> &Font {
        let mut font = self.scaled_font.get().Get();
        if font.is_null() {
            font = MakeGarbageCollected(unsafe { &*self.StyleRef().GetFont() }.clone());
            self.scaled_font.set(Member::from_ptr(font));
        }
        unsafe { &*font }
    }

    // cpp: layoutng_svg/svg_layout_objects.cc:159-173
    pub fn ComputeFontScale(object: &LayoutObject) -> f32 {
        if object.StyleRef().GetFontDescription().TextRendering()
            == TextRenderingMode::kGeometricPrecision
        {
            return 1.0;
        }
        let factor = crate::svg_text_scale::CalculateScreenFontSizeScalingFactor(object);
        if factor > 0.0 && factor.is_finite() {
            factor
        } else {
            1.0
        }
    }

    // Chromium layout_svg_inline_text.cc:183-223. The style font already
    // includes effective zoom. Compute the screen size from the specified
    // size, including when geometricPrecision forces a scale of one.
    pub fn ComputeNewScaledFontForStyle(
        object: &LayoutObject,
        scaling_factor: &mut f32,
    ) -> *const Font {
        *scaling_factor = Self::ComputeFontScale(object);
        let style = object.StyleRef();
        let description = style.GetFontDescription();
        // FontSizeFunctions::GetComputedSizeFromSpecifiedSize with
        // kDoNotApplyMinimumForFontSize (font_size_functions.cc:172-219).
        let specified = description.SpecifiedSize();
        let size = if specified.abs() < f32::EPSILON {
            0.0
        } else {
            (specified * *scaling_factor)
                .min(layout_style::style::computed_style_constants::kMaximumAllowedFontSize)
        };
        if size == description.ComputedSize() {
            // Text decorations require a distinct Font even at the same size.
            return MakeGarbageCollected(unsafe { &*style.GetFont() }.clone());
        }
        // The font resolver retains the base description and applies size
        // adjustment against the resolved primary face. Style's spacing
        // lengths already include zoom, independently of the font size.
        let zoom = style.EffectiveZoom();
        let mut families = Vec::new();
        let mut family: *const font_engine::description::FontFamily = description.Family();
        while !family.is_null() && !unsafe { &*family }.FamilyName().IsNull() {
            let current = unsafe { &*family };
            families.push(current.FamilyName().Utf8());
            family = current.Next();
        }
        let language = description.LocaleOrDefault().Ascii();
        let request = FontRequest::new_auto(
            f64::from(size),
            f64::from(description.LetterSpacing() * *scaling_factor / zoom),
            f64::from(description.WordSpacing() * *scaling_factor / zoom),
            PublicWritingMode(style.GetWritingMode()),
            &language,
            &families,
            description.Weight().RawValue() as f64 / 4.0,
            description.Style().RawValue() >= 14 * 4,
            description.Orientation(),
        )
        .WithBaseDescription(description);
        unsafe { &mut *CurrentFontResolver() }.Resolve(&request) as *const Font
    }

    // cpp: layoutng_svg/svg_layout_objects.cc:199-201
    pub fn UpdateScaledFont(&mut self) {
        let mut factor = self.scaling_factor;
        let font = Self::ComputeNewScaledFontForStyle(self, &mut factor);
        self.scaling_factor = factor;
        self.scaled_font.set(Member::from_ptr(font.cast_mut()));
    }
}

impl Deref for LayoutSVGInlineText {
    type Target = LayoutText;
    fn deref(&self) -> &Self::Target {
        &self.text
    }
}
impl DerefMut for LayoutSVGInlineText {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.text
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGInlineText, text) == 0);
impl Traceable for LayoutSVGInlineText {
    // cpp: layoutng_svg/svg_layout_objects.cc:148-151
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        visitor.Trace(&self.scaled_font.get());
        self.text.Trace(visitor);
    }
}
impl DowncastFrom<LayoutObject> for LayoutSVGInlineText {
    // cpp: layoutng_svg/layout_svg_inline_text.h:32-37
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.IsSVGInlineText()
    }
}

pub fn SvgInlineTextUpdateScaledFont(object: &mut LayoutObject) {
    unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGInlineText>() }.UpdateScaledFont()
}
pub fn SvgInlineTextScaledFont(object: &LayoutObject) -> *const Font {
    unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGInlineText>() }.ScaledFont()
}
pub fn SvgInlineTextScalingFactor(object: &LayoutObject) -> f32 {
    unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGInlineText>() }.SvgScalingFactor()
}
pub fn ComputeScaledSvgFont(object: &LayoutObject, factor: &mut f32) -> *const Font {
    LayoutSVGInlineText::ComputeNewScaledFontForStyle(object, factor)
}

#[cfg(test)]
mod tests {
    use super::NormalizeSvgWhitespace;
    use foundation::String as BlinkString;

    #[test]
    fn whitespace_normalization_preserves_storage_width_and_utf16_offsets() {
        let latin1 = NormalizeSvgWhitespace(BlinkString::from_latin1(&[b'A', b'\t', 0xe9]));
        assert!(latin1.Is8Bit());
        assert_eq!(latin1.Span8(), Some(&[b'A', b' ', 0xe9][..]));

        let utf16 = NormalizeSvgWhitespace(BlinkString::from_utf16(&[0xd800, 10, 0x4e2d, 13]));
        assert!(!utf16.Is8Bit());
        assert_eq!(utf16.Span16(), Some(&[0xd800, 32, 0x4e2d, 32][..]));
    }
}
