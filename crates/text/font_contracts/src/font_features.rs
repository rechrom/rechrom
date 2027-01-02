// cpp: font_engine/fonts/shaping/font_features.h:21-34
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FontFeatureTag {
    pub tag: u32,
}

impl FontFeatureTag {
    pub const fn new(tag: u32) -> Self {
        Self { tag }
    }
    pub const fn from_chars(c1: u8, c2: u8, c3: u8, c4: u8) -> Self {
        Self {
            tag: (((((c1 as u32) << 8) | c2 as u32) << 8 | c3 as u32) << 8) | c4 as u32,
        }
    }
}

impl From<FontFeatureTag> for u32 {
    fn from(value: FontFeatureTag) -> Self {
        value.tag
    }
}

// cpp: font_engine/fonts/shaping/font_features.h:39-42
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FontFeatureValue {
    pub tag: u32,
    pub value: u32,
}
