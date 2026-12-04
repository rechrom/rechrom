// C++: platform/fonts/custom_font_data.h (Chromium
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). Chromium's subclasses
// (CSSCustomFontData, BinaryDataFontFaceSource's data) belong to the CSS
// font-face loader, which Rechrom drives through `web_fonts` instead; no
// subclass exists here, so the base class is a concrete value with its
// default answers.
use foundation::{Traceable, Visitor};

// cpp: platform/fonts/custom_font_data.h:32-47
#[derive(Default)]
pub struct CustomFontData;

impl CustomFontData {
    pub fn BeginLoadIfNeeded(&self) {}
    pub fn IsLoading(&self) -> bool {
        false
    }
    pub fn IsLoadingFallback(&self) -> bool {
        false
    }
    pub fn ShouldSkipDrawing(&self) -> bool {
        false
    }
    pub fn IsPendingDataUrl(&self) -> bool {
        false
    }
}

impl Traceable for CustomFontData {
    fn Trace(&self, _visitor: &mut Visitor<'_>) {}
}
