//! Immutable renderer preferences for one Page. All colors are ARGB.
//! See renderer_preferences.h, layout_theme.cc and layout_theme_mac.mm.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarkerStyle {
    #[default]
    Wavy,
    Dotted,
    NativeSpellcheck,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextTheme {
    /// None preserves the originating foreground for a selected run.
    pub selection_foreground: Option<u32>,
    pub spelling: u32,
    pub grammar: u32,
    pub markers: MarkerStyle,
}

impl Default for TextTheme {
    fn default() -> Self {
        Self {
            selection_foreground: Some(0xffff_ffff),
            spelling: 0xffff_0000,
            grammar: 0xffc0_c0c0,
            markers: MarkerStyle::Wavy,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RendererTheme {
    pub text: TextTheme,
    pub focus_ring: u32,
    pub system_ui_alias: Option<&'static str>,
    pub mobile_media_controls: bool,
}

impl Default for RendererTheme {
    fn default() -> Self {
        Self {
            text: TextTheme::default(),
            focus_ring: 0xff10_1010,
            system_ui_alias: None,
            mobile_media_controls: false,
        }
    }
}
