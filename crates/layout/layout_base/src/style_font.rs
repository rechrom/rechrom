//! Only the native layout algorithms need the concrete Font they installed.
//! Keep this conversion here, outside both CSS and shared ComputedStyle.
use font_engine::description::Font;
use foundation::Member;
use layout_style::style::computed_style::{ComputedStyle, IStyleFont};

pub trait LayoutStyleFont {
    fn ResolvedFont(&self) -> *mut Font;
    fn GetFont(&self) -> *mut Font;
    fn ContainerFont(&self) -> *mut Font;
}

#[inline]
fn layout_font(binding: Member<dyn IStyleFont>) -> *mut Font {
    let Some(edge) = binding.GetNonNull() else {
        return std::ptr::null_mut();
    };
    // A different layout implementation may install its own IStyleFont.
    // Check the concrete type before recovering the original traced pointer.
    let value: &dyn std::any::Any = unsafe { edge.as_ref() };
    assert!(value.is::<Font>(), "foreign font on a native layout style");
    edge.as_ptr().cast::<Font>()
}

impl LayoutStyleFont for ComputedStyle {
    #[inline]
    fn ResolvedFont(&self) -> *mut Font {
        layout_font(self.FontBinding())
    }

    #[inline]
    fn GetFont(&self) -> *mut Font {
        let font = self.ResolvedFont();
        assert!(!font.is_null(), "layout font requested before binding");
        font
    }

    #[inline]
    fn ContainerFont(&self) -> *mut Font {
        layout_font(self.ContainerFontBinding())
    }
}
