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
    /// Width of a capsule-shaped mobile indicator, independent of its track.
    pub rounded_overlay_thumb_dip: Option<u8>,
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
    /// ScrollbarTheme::UsesFluentScrollbars(): the native theme is
    /// ScrollbarThemeFluent (scrollbar_theme_aura.cc:109-120,
    /// scrollbar_theme_fluent.cc:120-122), whose ButtonSize and ThumbRect
    /// override ScrollbarThemeAura's.
    pub uses_fluent_scrollbars: bool,
    /// ScrollbarThemeFluent::scrollbar_thumb_thickness_: the web theme
    /// engine's kPartScrollbarVerticalThumb width
    /// (scrollbar_theme_fluent.cc:28-30); NativeThemeFluent reports 9
    /// (native_theme_fluent.cc:79-81).
    pub fluent_thumb_thickness: i32,
    /// ScrollbarThemeFluent::scrollbar_button_length_: the web theme engine's
    /// kPartScrollbarUpArrow height (scrollbar_theme_fluent.cc:34-39);
    /// NativeThemeFluent::kScrollbarButtonSideLength 18
    /// (native_theme_fluent.h:38-39, native_theme_fluent.cc:75-77).
    pub fluent_button_length: i32,
    /// NativeThemeFluent::typeface_: the "Segoe Fluent Icons" typeface
    /// GetArrowIconTypeface matches through the platform font manager
    /// (native_theme_fluent.cc:339-345), which PaintArrowButton draws the
    /// arrows from (lines 235-255). The embedding matches it once per process,
    /// as the NativeTheme singleton caches typeface_. None: arrows are
    /// NativeThemeBase::PaintArrow triangles (lines 256-259).
    pub arrow_icon_typeface: Option<&'static ScrollbarArrowIconTypeface>,
}

impl ScrollbarThemeMetrics {
    /// NativeThemeFluent::GetArrowIconsAvailable (native_theme_fluent.cc:
    /// 60-62): whether the arrow icon typeface was matched.
    pub fn ArrowIconsAvailable(&self) -> bool {
        self.arrow_icon_typeface.is_some()
    }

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
            rounded_overlay_thumb_dip: None,
            is_solid_color: true,
            uses_macos_painted_scrollbars: false,
            allows_hit_test: true,
            should_disable_invisible_scrollbars: true,
            light_colors: ScrollbarColors::FluentLight(),
            dark_colors: ScrollbarColors::FluentDark(),
            uses_fluent_scrollbars: false,
            fluent_thumb_thickness: 0,
            fluent_button_length: 0,
            arrow_icon_typeface: None,
        }
    }
}

/// The "Segoe Fluent Icons" typeface NativeThemeFluent draws its arrow
/// glyphs from (native_theme_fluent.cc:235-255,339-345): the face the
/// platform font manager matched (its bytes and collection index, from
/// which each Skia consumer makes the SkTypeface) and the glyph of each
/// kCodePointMap code point through the face's cmap, as
/// SkTextBlob::MakeFromString maps it (SkFont::textToGlyphs). The embedding
/// matches the family through its platform font service; engines never open
/// the font. Identity is the address: the embedding keeps one per process.
pub struct ScrollbarArrowIconTypeface {
    pub face: font_contracts::resources::FontFace,
    /// Indexed by `ScrollbarArrowPart as usize`.
    pub glyphs: [u16; 4],
}

impl ScrollbarArrowIconTypeface {
    /// The family GetArrowIconTypeface matches (native_theme_fluent.cc:342).
    #[allow(non_upper_case_globals)]
    pub const kFamily: &'static str = "Segoe Fluent Icons";

    /// PaintArrowButton's kCodePointMap (native_theme_fluent.cc:236-241).
    pub fn CodePoint(part: ScrollbarArrowPart) -> char {
        match part {
            ScrollbarArrowPart::kScrollbarDownArrow => '\u{EDDC}',
            ScrollbarArrowPart::kScrollbarLeftArrow => '\u{EDD9}',
            ScrollbarArrowPart::kScrollbarRightArrow => '\u{EDDA}',
            ScrollbarArrowPart::kScrollbarUpArrow => '\u{EDDB}',
        }
    }

    /// The glyph id of `part`'s code point in `face`.
    pub fn Glyph(&self, part: ScrollbarArrowPart) -> u16 {
        self.glyphs[part as usize]
    }

    /// The face as a typeface a glyph display item names directly.
    pub fn Typeface(&'static self) -> crate::paint_resources::PaintTypeface {
        crate::paint_resources::PaintTypeface(&self.face)
    }
}

impl PartialEq for ScrollbarArrowIconTypeface {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl std::fmt::Debug for ScrollbarArrowIconTypeface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScrollbarArrowIconTypeface")
            .field("family", &self.face.resolved_family)
            .field("glyphs", &self.glyphs)
            .finish()
    }
}

/// One arrow glyph as PaintArrowButton draws it (native_theme_fluent.cc:
/// 243-255): `canvas->drawTextBlob(SkTextBlob::MakeFromString(code point,
/// font), bounding_rect.x(), bounding_rect.bottom(), fg_flags)` with
/// `SkFont font(typeface, bounding_rect.width())`, kAntiAlias edging,
/// subpixel positioning and anti-aliased fg_flags.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarArrowGlyphPaint {
    pub typeface: &'static ScrollbarArrowIconTypeface,
    pub part: ScrollbarArrowPart,
    /// The text blob origin: (bounding_rect.x(), bounding_rect.bottom()).
    pub origin: foundation::LayoutOffset,
    /// The SkFont size: bounding_rect.width().
    pub size: f64,
}

impl ScrollbarArrowGlyphPaint {
    /// The kCodePointMap code point of the arrow (native_theme_fluent.cc:
    /// 236-241), the text SkTextBlob::MakeFromString maps.
    pub fn CodePoint(&self) -> char {
        ScrollbarArrowIconTypeface::CodePoint(self.part)
    }

    /// The arrow's glyph id in the typeface.
    pub fn GlyphId(&self) -> u16 {
        self.typeface.Glyph(self.part)
    }
}

/// The arrow parts of NativeTheme (native_theme.h kScrollbarDownArrow ...
/// kScrollbarUpArrow).
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollbarArrowPart {
    kScrollbarDownArrow,
    kScrollbarLeftArrow,
    kScrollbarRightArrow,
    #[default]
    kScrollbarUpArrow,
}

/// One classic arrow button as NativeThemeFluent::PaintArrowButton paints it
/// (native_theme_fluent.cc:154-260), resolved for the button's
/// ButtonPartPaintingParams state (scrollbar_theme_aura.cc:88-105): the
/// background rect and color, and the arrow (triangle or icon glyph) and
/// color. All
/// coordinates are in the scrollbar owner's space, like the track.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollbarArrowButtonPaint {
    pub offset: foundation::LayoutOffset,
    pub size: foundation::LayoutSize,
    pub background: Color,
    pub foreground: Color,
    /// NativeThemeBase::PathForArrow over NativeThemeFluent::GetArrowRect
    /// (native_theme_base.cc:500-538, native_theme_fluent.cc:83-123): a
    /// closed triangle, filled without anti-aliasing. None when the theme
    /// paints no arrow (a non-Fluent theme or an empty button).
    pub arrow: Option<[foundation::LayoutOffset; 3]>,
    /// The Segoe Fluent Icons glyph PaintArrowButton draws instead of the
    /// triangle when the arrow icon typeface is available
    /// (native_theme_fluent.cc:235-255). At most one of `arrow` and
    /// `arrow_glyph` is set.
    pub arrow_glyph: Option<ScrollbarArrowGlyphPaint>,
}

/// The gfx::RectF arithmetic NativeThemeFluent's arrow geometry runs on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ArrowRectF {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl ArrowRectF {
    // gfx::RectF::ClampToCenteredSize (ui/gfx/geometry/rect_f.cc).
    fn ClampToCenteredSize(&mut self, width: f32, height: f32) {
        let new_width = self.width.min(width);
        let new_height = self.height.min(height);
        self.x += (self.width - new_width) / 2.0;
        self.y += (self.height - new_height) / 2.0;
        self.width = new_width;
        self.height = new_height;
    }
}

/// NativeThemeFluent::kScrollbarButtonSideLength (native_theme_fluent.h:39).
#[allow(non_upper_case_globals)]
pub const kFluentScrollbarButtonSideLength: i32 = 18;

/// NativeThemeFluent::GetArrowRect (native_theme_fluent.cc:83-123).
pub fn FluentArrowRect(
    rect: ArrowRectF,
    part: ScrollbarArrowPart,
    state: ScrollbarPartState,
    arrow_icons_available: bool,
) -> ArrowRectF {
    let mut unscaled_arrow_side = 9;
    if state == ScrollbarPartState::kPressed {
        unscaled_arrow_side = if arrow_icons_available { 8 } else { 7 };
    }
    let min_rect_side = rect.width.min(rect.height) as i32;
    let max_rect_side = rect.width.max(rect.height) as i32;
    let scale_factor = max_rect_side as f32 / kFluentScrollbarButtonSideLength as f32;
    // base::ClampCeil.
    let mut arrow_side = (unscaled_arrow_side as f32 * scale_factor).ceil() as i32;
    let mut arrow_rect = rect;
    if arrow_icons_available {
        arrow_rect.ClampToCenteredSize(arrow_side as f32, arrow_side as f32);
    } else {
        // C++ `%` keeps the dividend's sign, as Rust's does.
        arrow_side += (min_rect_side - arrow_side) % 2;
        arrow_rect.ClampToCenteredSize(arrow_side as f32, arrow_side as f32);
        arrow_rect.x = arrow_rect.x.floor();
        arrow_rect.y = arrow_rect.y.floor();
    }
    let unscaled_offset = if matches!(
        part,
        ScrollbarArrowPart::kScrollbarUpArrow | ScrollbarArrowPart::kScrollbarLeftArrow
    ) {
        -1.0
    } else {
        1.0f32
    };
    // std::round: half away from zero, as f32::round.
    let offset = (unscaled_offset * scale_factor).round();
    if matches!(
        part,
        ScrollbarArrowPart::kScrollbarUpArrow | ScrollbarArrowPart::kScrollbarDownArrow
    ) {
        arrow_rect.y += offset;
    } else {
        arrow_rect.x += offset;
    }
    arrow_rect
}

/// NativeThemeBase::PathForArrow (native_theme_base.cc:510-538): the three
/// points of the closed arrow triangle.
pub fn PathForArrow(rect: ArrowRectF, part: ScrollbarArrowPart) -> [(f32, f32); 3] {
    // base::ClampRound rounds half away from zero.
    let mut points = if matches!(
        part,
        ScrollbarArrowPart::kScrollbarUpArrow | ScrollbarArrowPart::kScrollbarDownArrow
    ) {
        // Draw up-pointing arrow.
        let arrow_height = rect.height.round() as i32 / 2 + 1;
        let start = (rect.x, rect.y + rect.height - (arrow_height / 2) as f32 + 1.0);
        let second = (start.0 + rect.width, start.1);
        let third = (second.0 - rect.width / 2.0, second.1 - arrow_height as f32);
        [start, second, third]
    } else {
        // Draw right-pointing arrow.
        let arrow_width = rect.width.round() as i32 / 2 + 1;
        let start = (rect.x + (arrow_width / 2) as f32, rect.y);
        let second = (start.0, start.1 + rect.height);
        let third = (second.0 + arrow_width as f32, second.1 - rect.height / 2.0);
        [start, second, third]
    };
    // Mirror the above path for down/left about the rect's center.
    if matches!(
        part,
        ScrollbarArrowPart::kScrollbarDownArrow | ScrollbarArrowPart::kScrollbarLeftArrow
    ) {
        let vertical = part == ScrollbarArrowPart::kScrollbarDownArrow;
        let center = (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        for point in &mut points {
            if vertical {
                point.1 = 2.0 * center.1 - point.1;
            } else {
                point.0 = 2.0 * center.0 - point.0;
            }
        }
    }
    points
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

    /// NativeThemeFluent::PaintScrollbarTrack: the extra params' track color
    /// (`scrollbar-color`) or kColorWebNativeControlScrollbarTrack
    /// (native_theme_fluent.cc:321-324).
    pub fn TrackColorWith(&self, overrides: &ScrollbarColorOverrides) -> Color {
        overrides.track.unwrap_or(self.track)
    }

    /// NativeThemeFluent::PaintScrollbarCorner: the extra params' track color
    /// or kColorWebNativeControlScrollbarCorner (native_theme_fluent.cc:
    /// 327-337).
    pub fn CornerColorWith(&self, overrides: &ScrollbarColorOverrides) -> Color {
        overrides.track.unwrap_or(self.corner)
    }

    /// NativeThemeBase::GetScrollbarThumbColor (native_theme_base.cc:131-150):
    /// a `scrollbar-color` thumb, made contrasting for the hovered and
    /// pressed states against the track, else the ColorProvider thumb colors.
    pub fn ThumbColorWith(
        &self,
        state: ScrollbarPartState,
        minimal_mode: bool,
        overrides: &ScrollbarColorOverrides,
    ) -> Color {
        let bg_color = overrides.track.unwrap_or(self.track);
        if let Some(color) = overrides.ContrastingColorForScrollbarPart(
            overrides.thumb,
            Some(bg_color),
            state,
        ) {
            return color;
        }
        self.ThumbColor(state, minimal_mode)
    }

    /// GetScrollbarArrowBackgroundColor: NativeThemeFluent takes the track
    /// color as is (native_theme_fluent.cc:140-152); NativeThemeBase makes it
    /// contrasting for the state (native_theme_base.cc:450-465).
    pub fn ArrowBackgroundColorWith(
        &self,
        state: ScrollbarPartState,
        overrides: &ScrollbarColorOverrides,
    ) -> Color {
        if overrides.fluent {
            return overrides.track.unwrap_or_else(|| self.ArrowBackgroundColor(state));
        }
        overrides
            .ContrastingColorForScrollbarPart(overrides.track, None, state)
            .unwrap_or_else(|| self.ArrowBackgroundColor(state))
    }

    /// NativeThemeBase::GetScrollbarArrowForegroundColor
    /// (native_theme_base.cc:467-481): the thumb color, contrasting with the
    /// button background for the state, else the ColorProvider arrow colors.
    pub fn ArrowForegroundColorWith(
        &self,
        bg_color: Color,
        state: ScrollbarPartState,
        overrides: &ScrollbarColorOverrides,
    ) -> Color {
        overrides
            .ContrastingColorForScrollbarPart(overrides.thumb, Some(bg_color), state)
            .unwrap_or_else(|| self.ArrowForegroundColor(state))
    }
}

/// The `scrollbar-color` values ScrollbarThemeAura puts in the
/// WebThemeEngine extra params of every scrollbar part
/// (scrollbar_theme_aura.cc:291-293,324-330,371-377): Scrollbar::
/// ScrollbarThumbColor / ScrollbarTrackColor (scrollbar.cc:928-945),
/// already converted to SkColor. `fluent` selects NativeThemeFluent's
/// overrides of the NativeThemeBase color functions.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollbarColorOverrides {
    pub thumb: Option<Color>,
    pub track: Option<Color>,
    pub fluent: bool,
}

impl ScrollbarColorOverrides {
    /// `color.toSkColor4f().toSkColor()`: the extra params carry 8-bit
    /// SkColors.
    pub fn new(thumb: Option<Color>, track: Option<Color>, fluent: bool) -> Self {
        Self {
            thumb: thumb.map(|color| color_utils::FromSkColor(color_utils::ToSkColor(color))),
            track: track.map(|color| color_utils::FromSkColor(color_utils::ToSkColor(color))),
            fluent,
        }
    }

    /// GetScrollbarPartContrastRatioForState: NativeThemeFluent 1.8
    /// (native_theme_fluent.cc:135-138), NativeThemeBase 2.15
    /// (native_theme_base.cc:360-363).
    fn ScrollbarPartContrastRatio(&self) -> f32 {
        if self.fluent { 1.8 } else { 2.15 }
    }

    /// NativeThemeBase::GetContrastingColorForScrollbarPart
    /// (native_theme_base.cc:570-597).
    fn ContrastingColorForScrollbarPart(
        &self,
        fg_color: Option<Color>,
        bg_color: Option<Color>,
        state: ScrollbarPartState,
    ) -> Option<Color> {
        let fg = color_utils::ToSkColor(fg_color?);
        if (state != ScrollbarPartState::kHovered && state != ScrollbarPartState::kPressed)
            || color_utils::GetA(fg) == 0
        {
            return fg_color;
        }
        let resulting_color = color_utils::BlendForMinContrast(
            fg,
            color_utils::SetA(fg, 0xFF),
            self.ScrollbarPartContrastRatio(),
        );
        let Some(bg_color) = bg_color else {
            return Some(color_utils::FromSkColor(resulting_color));
        };
        Some(color_utils::FromSkColor(color_utils::BlendForMinContrast(
            resulting_color,
            color_utils::SetA(color_utils::ToSkColor(bg_color), 0xFF),
            color_utils::kMinimumVisibleContrastRatio,
        )))
    }
}

/// The ui/gfx/color_utils.cc functions GetContrastingColorForScrollbarPart
/// needs, on 8-bit ARGB SkColors.
#[allow(non_upper_case_globals)]
mod color_utils {
    use super::Color;

    // ui/gfx/color_utils.h:kMinimumVisibleContrastRatio.
    pub const kMinimumVisibleContrastRatio: f32 = 3.0;
    // color_utils.cc:35-42: g_darkest_color (gfx::kGoogleGrey900) and the
    // luminance midpoint between it and white.
    const kDarkestColor: u32 = 0xFF20_2124;
    const kLuminanceMidpoint: f32 = 0.211692036;
    const kWhite: u32 = 0xFFFF_FFFF;

    pub fn GetA(color: u32) -> u32 {
        color >> 24
    }
    fn GetR(color: u32) -> u32 {
        (color >> 16) & 0xFF
    }
    fn GetG(color: u32) -> u32 {
        (color >> 8) & 0xFF
    }
    fn GetB(color: u32) -> u32 {
        color & 0xFF
    }
    pub fn SetA(color: u32, alpha: u32) -> u32 {
        (color & 0x00FF_FFFF) | (alpha << 24)
    }
    fn SetARGB(a: u32, r: u32, g: u32, b: u32) -> u32 {
        (a << 24) | (r << 16) | (g << 8) | b
    }

    // SkColor4f::toSkColor: pin to [0, 1], scale and round.
    pub fn ToSkColor(color: Color) -> u32 {
        let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        SetARGB(
            channel(color.alpha),
            channel(color.red),
            channel(color.green),
            channel(color.blue),
        )
    }

    pub fn FromSkColor(color: u32) -> Color {
        Color {
            red: GetR(color) as f32 / 255.0,
            green: GetG(color) as f32 / 255.0,
            blue: GetB(color) as f32 / 255.0,
            alpha: GetA(color) as f32 / 255.0,
        }
    }

    // color_utils.cc:62-68.
    fn Linearize(component: f32) -> f32 {
        if component <= 0.04045 {
            component / 12.92
        } else {
            ((component + 0.055) / 1.055).powf(2.4)
        }
    }

    // color_utils.cc:421-428.
    fn GetRelativeLuminance(color: u32) -> f32 {
        0.2126 * Linearize(GetR(color) as f32 / 255.0)
            + 0.7152 * Linearize(GetG(color) as f32 / 255.0)
            + 0.0722 * Linearize(GetB(color) as f32 / 255.0)
    }

    // color_utils.cc:412-419.
    fn GetContrastRatio(luminance_a: f32, luminance_b: f32) -> f32 {
        let a = luminance_a + 0.05;
        let b = luminance_b + 0.05;
        if a > b { a / b } else { b / a }
    }

    // base::ClampRound<U8CPU>.
    fn ClampRound(value: f32) -> u32 {
        value.round().clamp(0.0, 255.0) as u32
    }

    // color_utils.cc:577-610.
    fn AlphaBlend(foreground: u32, background: u32, alpha: f32) -> u32 {
        if alpha == 0.0 {
            return background;
        }
        if alpha == 1.0 {
            return foreground;
        }
        let f_alpha = GetA(foreground) as f32;
        let b_alpha = GetA(background) as f32;
        let normalizer = f_alpha * alpha + b_alpha * (1.0 - alpha);
        if normalizer == 0.0 {
            return 0;
        }
        let f_weight = f_alpha * alpha / normalizer;
        let b_weight = b_alpha * (1.0 - alpha) / normalizer;
        let mix = |f: u32, b: u32| f as f32 * f_weight + b as f32 * b_weight;
        SetARGB(
            ClampRound(normalizer),
            ClampRound(mix(GetR(foreground), GetR(background))),
            ClampRound(mix(GetG(foreground), GetG(background))),
            ClampRound(mix(GetB(foreground), GetB(background))),
        )
    }

    // color_utils.cc:612-615.
    fn GetResultingPaintColor(foreground: u32, background: u32) -> u32 {
        AlphaBlend(
            SetA(foreground, 0xFF),
            background,
            GetA(foreground) as f32 / 255.0,
        )
    }

    // color_utils.cc:617-623.
    fn GetColorWithMaxContrast(color: u32) -> u32 {
        if GetRelativeLuminance(color) < kLuminanceMidpoint {
            kWhite
        } else {
            kDarkestColor
        }
    }

    // color_utils.cc:647-680, without a high-contrast foreground.
    pub fn BlendForMinContrast(default_foreground: u32, background: u32, contrast_ratio: f32) -> u32 {
        let default_foreground = GetResultingPaintColor(default_foreground, background);
        let background_luminance = GetRelativeLuminance(background);
        if GetContrastRatio(GetRelativeLuminance(default_foreground), background_luminance)
            >= contrast_ratio
        {
            return default_foreground;
        }
        let target_foreground =
            GetResultingPaintColor(GetColorWithMaxContrast(background), background);
        let mut best_color = target_foreground;
        let (mut low, mut high) = (0u32, 256u32);
        while low < high {
            // std::midpoint on ints rounds toward `low`.
            let alpha = low + (high - low) / 2;
            let color = AlphaBlend(target_foreground, default_foreground, alpha as f32 / 255.0);
            if GetContrastRatio(GetRelativeLuminance(color), background_luminance) >= contrast_ratio {
                best_color = color;
                high = alpha;
            } else {
                low = alpha + 1;
            }
        }
        best_color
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
