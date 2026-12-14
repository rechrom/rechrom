pub use foundation::PaintColor as Color;

// cpp: layoutng/internal/layout_input_types.h:19-23
pub use foundation::LayoutIntSize as IntSize;

// cpp: layoutng/internal/layout_input_types.h:25-37
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarThemeMetrics {
    pub auto_thickness: i32,
    pub thin_thickness: i32,
    pub minimum_thumb_length: i32,
    pub has_buttons: bool,
    pub uses_overlay_scrollbars: bool,
    /// ScrollbarTheme::IsSolidColor(). Native macOS scrollbars are painted;
    /// keep the platform choice as input rather than inferring it in cc.
    pub is_solid_color: bool,
    /// Selects NativeThemeMac thumb rasterization for the painted path.
    pub uses_macos_painted_scrollbars: bool,
    /// ScrollbarTheme::AllowsHitTest(). Most desktop themes allow it; mobile
    /// overlay themes may disable scrollbar hit testing entirely.
    pub allows_hit_test: bool,
    /// ScrollbarTheme::ShouldDisableInvisibleScrollbars(). Platform themes
    /// resolve this before Layout; the macOS theme supplies false.
    pub should_disable_invisible_scrollbars: bool,
    /// The web ColorProvider's scrollbar colors for the light color scheme
    /// (Scrollbar::GetColorProvider(kLight), scrollbar.cc).
    pub light_colors: ScrollbarColors,
    /// The web ColorProvider's scrollbar colors for the dark color scheme
    /// (Scrollbar::GetColorProvider(kDark), scrollbar.cc).
    pub dark_colors: ScrollbarColors,
}

impl ScrollbarThemeMetrics {
    /// The ColorProvider a scrollbar paints with: ScrollbarThemeAura passes
    /// `scrollbar.GetColorProvider(scrollbar.UsedColorScheme())` to every
    /// WebThemeEngine::Paint call (scrollbar_theme_aura.cc:297-305,333-338,
    /// 358-363, 499-505).
    pub fn ColorsForScheme(&self, dark: bool) -> &ScrollbarColors {
        if dark {
            &self.dark_colors
        } else {
            &self.light_colors
        }
    }
}

impl Default for ScrollbarThemeMetrics {
    fn default() -> Self {
        Self {
            auto_thickness: 0,
            thin_thickness: 0,
            minimum_thumb_length: 0,
            has_buttons: false,
            uses_overlay_scrollbars: false,
            is_solid_color: true,
            uses_macos_painted_scrollbars: false,
            allows_hit_test: true,
            should_disable_invisible_scrollbars: true,
            light_colors: ScrollbarColors::FluentLight(),
            dark_colors: ScrollbarColors::FluentDark(),
        }
    }
}

/// NativeTheme::State, the state WebThemeEngine paints a scrollbar part in
/// (native_theme.h; Scrollbar::GetStateForPart, scrollbar.cc:156-176).
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollbarPartState {
    kDisabled,
    kHovered,
    #[default]
    kNormal,
    kPressed,
}

/// The ColorProvider values of the web-native scrollbar ColorIds
/// (ui/color/color_id.h:585-597) for one color scheme and contrast mode.
/// NativeThemeFluent / NativeThemeBase read nothing else when they paint a
/// scrollbar part without `scrollbar-color` overrides
/// (native_theme_fluent.cc:140-152,262-337; native_theme_base.cc:131-150,
/// 291-352,443-481).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarColors {
    pub arrow_background_disabled: Color,
    pub arrow_background_hovered: Color,
    pub arrow_background_pressed: Color,
    pub arrow_foreground: Color,
    pub arrow_foreground_disabled: Color,
    pub arrow_foreground_hovered: Color,
    pub arrow_foreground_pressed: Color,
    pub corner: Color,
    pub thumb: Color,
    pub thumb_hovered: Color,
    pub thumb_overlay_minimal_mode: Color,
    pub thumb_pressed: Color,
    pub track: Color,
}

const fn Rgb(red: u8, green: u8, blue: u8) -> Color {
    Color {
        red: red as f32 / 255.0,
        green: green as f32 / 255.0,
        blue: blue as f32 / 255.0,
        alpha: 1.0,
    }
}

const fn Argb(alpha: u8, red: u8, green: u8, blue: u8) -> Color {
    Color {
        red: red as f32 / 255.0,
        green: green as f32 / 255.0,
        blue: blue as f32 / 255.0,
        alpha: alpha as f32 / 255.0,
    }
}

impl ScrollbarColors {
    /// The renderer's web ColorProvider in normal contrast with Fluent
    /// scrollbars enabled: AddColorMixers runs AddFluentUiColorMixer after
    /// the UI mixers whenever IsFluentScrollbarEnabled()
    /// (ui/color/color_mixers.cc:24-45), overriding the defaults of
    /// CompleteDefaultWebNativeRendererColorIdsDefinition
    /// (color_provider_utils.cc:625-802) with
    /// fluent_ui_color_mixer.cc:16-37 and
    /// CompleteFluentScrollbarColorsDefinition
    /// (color_provider_utils.cc:527-542).
    const fn Fluent(
        defaults: ScrollbarColors,
        arrow_foreground: Color,
        arrow_foreground_pressed: Color,
        corner: Color,
    ) -> Self {
        Self {
            // fluent_ui_color_mixer.cc:22-23.
            arrow_background_disabled: corner,
            // CompleteFluentScrollbarColorsDefinition:
            // ArrowBackgroundHovered = Corner, ArrowBackgroundPressed =
            // ArrowBackgroundHovered.
            arrow_background_hovered: corner,
            arrow_background_pressed: corner,
            arrow_foreground,
            // fluent_ui_color_mixer.cc:27-28.
            arrow_foreground_disabled: arrow_foreground,
            // ArrowForegroundHovered = ArrowForegroundPressed.
            arrow_foreground_hovered: arrow_foreground_pressed,
            arrow_foreground_pressed,
            corner,
            // Thumb = ArrowForeground; ThumbHovered = ArrowForegroundPressed;
            // ThumbPressed = ThumbHovered.
            thumb: arrow_foreground,
            thumb_hovered: arrow_foreground_pressed,
            // Not overridden by the Fluent mixer.
            thumb_overlay_minimal_mode: defaults.thumb_overlay_minimal_mode,
            thumb_pressed: arrow_foreground_pressed,
            // Track = Corner.
            track: corner,
        }
    }

    /// fluent_ui_color_mixer.cc:24-34, light: ArrowForeground #8B8B8B,
    /// ArrowForegroundPressed #636363, Corner #FCFCFC.
    pub const fn FluentLight() -> Self {
        Self::Fluent(
            Self::DefaultLight(),
            Rgb(0x8B, 0x8B, 0x8B),
            Rgb(0x63, 0x63, 0x63),
            Rgb(0xFC, 0xFC, 0xFC),
        )
    }

    /// fluent_ui_color_mixer.cc:24-34, dark: ArrowForeground #9F9F9F,
    /// ArrowForegroundPressed #D1D1D1, Corner #2C2C2C.
    pub const fn FluentDark() -> Self {
        Self::Fluent(
            Self::DefaultDark(),
            Rgb(0x9F, 0x9F, 0x9F),
            Rgb(0xD1, 0xD1, 0xD1),
            Rgb(0x2C, 0x2C, 0x2C),
        )
    }

    /// CompleteDefaultWebNativeRendererColorIdsDefinition, light
    /// (color_provider_utils.cc:759-784).
    pub const fn DefaultLight() -> Self {
        Self {
            arrow_background_disabled: Rgb(0xF1, 0xF1, 0xF1),
            arrow_background_hovered: Rgb(0xD2, 0xD2, 0xD2),
            arrow_background_pressed: Rgb(0x78, 0x78, 0x78),
            arrow_foreground: Rgb(0x50, 0x50, 0x50),
            arrow_foreground_disabled: Argb(0x4D, 0x50, 0x50, 0x50),
            arrow_foreground_hovered: Rgb(0x00, 0x00, 0x00),
            arrow_foreground_pressed: Rgb(0xFF, 0xFF, 0xFF),
            corner: Rgb(0xDC, 0xDC, 0xDC),
            thumb: Argb(0x33, 0x00, 0x00, 0x00),
            thumb_hovered: Argb(0x4D, 0x00, 0x00, 0x00),
            thumb_overlay_minimal_mode: Argb(0x72, 0x00, 0x00, 0x00),
            thumb_pressed: Argb(0x80, 0x00, 0x00, 0x00),
            track: Rgb(0xF1, 0xF1, 0xF1),
        }
    }

    /// CompleteDefaultWebNativeRendererColorIdsDefinition, dark
    /// (color_provider_utils.cc:676-700).
    pub const fn DefaultDark() -> Self {
        Self {
            arrow_background_disabled: Rgb(0x36, 0x36, 0x36),
            arrow_background_hovered: Rgb(0x4F, 0x4F, 0x4F),
            arrow_background_pressed: Rgb(0xB1, 0xB1, 0xB1),
            arrow_foreground: Rgb(0xFF, 0xFF, 0xFF),
            arrow_foreground_disabled: Rgb(0xAF, 0xAF, 0xAF),
            arrow_foreground_hovered: Rgb(0xFF, 0xFF, 0xFF),
            arrow_foreground_pressed: Rgb(0x00, 0x00, 0x00),
            corner: Rgb(0x12, 0x12, 0x12),
            thumb: Argb(0x33, 0xFF, 0xFF, 0xFF),
            thumb_hovered: Argb(0x4D, 0xFF, 0xFF, 0xFF),
            thumb_overlay_minimal_mode: Argb(0x8B, 0xFF, 0xFF, 0xFF),
            thumb_pressed: Argb(0x80, 0xFF, 0xFF, 0xFF),
            track: Rgb(0x42, 0x42, 0x42),
        }
    }

    /// NativeThemeBase::GetScrollbarThumbColor without `scrollbar-color`:
    /// kScrollbarThumbColors indexed by state, {Thumb, ThumbHovered, Thumb,
    /// ThumbPressed} (native_theme_base.cc:131-150); NativeThemeFluent's
    /// GetScrollbarThumbColorId picks ThumbOverlayMinimalMode for a
    /// minimal-mode thumb that is neither hovered nor pressed
    /// (native_theme_fluent.cc:125-133).
    pub fn ThumbColor(&self, state: ScrollbarPartState, minimal_mode: bool) -> Color {
        if minimal_mode
            && state != ScrollbarPartState::kHovered
            && state != ScrollbarPartState::kPressed
        {
            return self.thumb_overlay_minimal_mode;
        }
        match state {
            ScrollbarPartState::kHovered => self.thumb_hovered,
            ScrollbarPartState::kPressed => self.thumb_pressed,
            ScrollbarPartState::kDisabled | ScrollbarPartState::kNormal => self.thumb,
        }
    }

    /// NativeThemeFluent::GetScrollbarArrowBackgroundColor without
    /// `scrollbar-color`: kScrollbarArrowBackgroundColors indexed by state
    /// (native_theme_fluent.cc:140-152), mapped by GetControlColor; the
    /// normal background is kColorWebNativeControlScrollbarTrack
    /// (native_theme_base.cc:323-329).
    pub fn ArrowBackgroundColor(&self, state: ScrollbarPartState) -> Color {
        match state {
            ScrollbarPartState::kDisabled => self.arrow_background_disabled,
            ScrollbarPartState::kHovered => self.arrow_background_hovered,
            ScrollbarPartState::kNormal => self.track,
            ScrollbarPartState::kPressed => self.arrow_background_pressed,
        }
    }

    /// NativeThemeBase::GetScrollbarArrowForegroundColor without
    /// `scrollbar-color`: kScrollbarArrowColors indexed by state
    /// (native_theme_base.cc:467-481, 330-336).
    pub fn ArrowForegroundColor(&self, state: ScrollbarPartState) -> Color {
        match state {
            ScrollbarPartState::kDisabled => self.arrow_foreground_disabled,
            ScrollbarPartState::kHovered => self.arrow_foreground_hovered,
            ScrollbarPartState::kNormal => self.arrow_foreground,
            ScrollbarPartState::kPressed => self.arrow_foreground_pressed,
        }
    }
}

// cpp: layoutng/internal/layout_input_types.h:39-43
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ControlThemeMetrics {
    pub checkbox: Option<IntSize>,
    pub radio: Option<IntSize>,
    /// WebThemeEngine::GetSize(kPartScrollbarUpArrow) in DIP: the web
    /// NativeTheme instance's GetPartSize (native_theme_base.cc:87-113),
    /// read by LayoutThemeDefault::MenuListArrowWidthInDIP
    /// (layout_theme_default.cc:91-96) for native select popup padding.
    /// None is the theme reporting no size; Chromium then uses 15.
    pub scrollbar_up_arrow: Option<IntSize>,
}
