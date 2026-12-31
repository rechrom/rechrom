// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! LayoutTheme system colors consumed by StyleCascade when it applies a
//! system-color keyword (longhands_custom.cc:2396-2430 Color::ApplyValue) and by the
//! forced-colors adjustment.
#![allow(non_snake_case)]

use style_values::CSSValueID;
use layout_style::css::style_color::StyleColor;
use layout_style::style::color_scheme::mojom::blink::ColorScheme;

/// The Page's ColorProvider as LayoutTheme::SystemColor reads it
/// (Document::GetColorProviderForPainting): the platform's native colors the
/// browser's AddCssSystemColorMixer maps onto the CSS system colors
/// (ui/color/css_system_color_mixer.cc:111-123). Rechrom installs the
/// provider only where Chromium maps native colors (Windows); without one
/// resolution takes LayoutTheme::DefaultSystemColor below.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SystemColorContext {
    pub native_system_colors: Option<style_values::NativeSystemColors>,
}

// The CSS system colors of the renderer ColorProvider (ui/color/color_id.h
// kColorCssSystem*) LayoutTheme::SystemColorFromColorProvider reads.
#[derive(Clone, Copy)]
enum CssSystemColorId {
    ActiveText,
    BtnFace,
    BtnText,
    Field,
    FieldText,
    GrayText,
    Highlight,
    HighlightText,
    LinkText,
    VisitedText,
    Window,
    WindowText,
}

// ColorProvider::GetColor for a kColorCssSystem* id: AddCssSystemColorMixer
// (css_system_color_mixer.cc:111-123) runs CompleteDefaultCssSystemColor
// Definition (color_provider_utils.cc:592-623) and then, on Windows,
// MapNativeColorsToCssSystemColors (win/css_system_color_mixer_win.cc:14-35),
// which only maps in light mode (forced colors take the forced-colors UA
// path).
fn CssSystemColor(
    id: CssSystemColorId,
    dark: bool,
    native: &style_values::NativeSystemColors,
) -> u32 {
    use CssSystemColorId::*;
    if !dark {
        return match id {
            BtnFace => native.btn_face,
            BtnText => native.btn_text,
            GrayText => native.gray_text,
            Highlight => native.highlight,
            HighlightText => native.highlight_text,
            Window | Field => native.window,
            WindowText | FieldText => native.window_text,
            ActiveText | LinkText | VisitedText => native.hotlight,
        };
    }
    match id {
        ActiveText => 0xFFFF0000,
        GrayText => 0xFF808080,
        Highlight => 0xFF1967D2,
        HighlightText => 0xFFFFFFFF,
        BtnFace => 0xFF6B6B6B,
        BtnText => 0xFFFFFFFF,
        Field => 0xFF3B3B3B,
        FieldText => 0xFFFFFFFF,
        Window => 0xFF121212,
        WindowText => 0xFFFFFFFF,
        LinkText => 0xFF9E9EFF,
        VisitedText => 0xFFD0ADF0,
    }
}

// color.cc:69-79 kCStartAlpha / kCEndAlpha / kCAlphaIncrement and
// BlendComponent.
fn BlendComponent(c: i32, a: i32) -> i32 {
    let alpha = a as f32 / 255.0;
    let white_blend = 255 - a;
    ((c - white_blend) as f32 / alpha) as i32
}

// color.cc:1214-1236 Color::BlendWithWhite for an opaque color.
fn BlendWithWhite(rgba: u32) -> foundation::Color {
    let opaque = foundation::Color::FromRGBA32(rgba);
    if rgba >> 24 != 0xFF {
        return opaque;
    }
    let (red, green, blue) = (
        ((rgba >> 16) & 0xFF) as i32,
        ((rgba >> 8) & 0xFF) as i32,
        (rgba & 0xFF) as i32,
    );
    let mut new_color = opaque;
    let mut alpha = 153;
    while alpha <= 204 {
        let r = BlendComponent(red, alpha);
        let g = BlendComponent(green, alpha);
        let b = BlendComponent(blue, alpha);
        new_color = foundation::Color::FromRGBA(r, g, b, alpha);
        if r >= 0 && g >= 0 && b >= 0 {
            break;
        }
        alpha += 17;
    }
    new_color
}

// cpp: layout_theme.cc LayoutTheme::SystemColorFromColorProvider and
// SystemHighlightFromColorProvider; keywords the provider does not map fall
// back to DefaultSystemColor.
fn SystemColorFromColorProvider(
    keyword: CSSValueID,
    scheme: ColorScheme,
    native: &style_values::NativeSystemColors,
) -> Option<foundation::Color> {
    use CSSValueID::*;
    use CssSystemColorId as Id;
    let dark = scheme == ColorScheme::kDark;
    let id = match keyword {
        kActivetext => Id::ActiveText,
        kButtonface | kButtonhighlight | kButtonshadow | kThreedface => Id::BtnFace,
        kButtonborder | kButtontext | kActiveborder | kInactiveborder | kThreeddarkshadow
        | kThreedhighlight | kThreedlightshadow | kThreedshadow | kWindowframe => Id::BtnText,
        kField => Id::Field,
        kFieldtext => Id::FieldText,
        kGraytext => Id::GrayText,
        kHighlight => return Some(BlendWithWhite(CssSystemColor(Id::Highlight, dark, native))),
        kHighlighttext => Id::HighlightText,
        kLinktext => Id::LinkText,
        kVisitedtext => Id::VisitedText,
        // CSSActiveCaptionMapsToCanvas is stable
        // (runtime_enabled_features.json5), so ActiveCaption takes Window.
        kCanvas | kActivecaption => Id::Window,
        kAppworkspace | kBackground | kInactivecaption | kInfobackground | kMenu | kScrollbar
        | kWindow => Id::Window,
        kCanvastext | kCaptiontext | kInfotext | kMenutext | kWindowtext => Id::WindowText,
        _ => return DefaultForcedSystemColor(keyword, scheme),
    };
    Some(foundation::Color::FromRGBA32(CssSystemColor(id, dark, native)))
}

// cpp: layout_theme.cc:626-743 DefaultSystemColor. These entries are the
// platform-independent portion needed by the forced-colors UA sheet and the
// three internal forced-color initial values. Platform-dependent selection,
// accent and search colors need a platform LayoutTheme owner.
fn DefaultForcedSystemColor(keyword: CSSValueID, scheme: ColorScheme) -> Option<foundation::Color> {
    use CSSValueID::*;
    let dark = scheme == ColorScheme::kDark;
    let rgba = match keyword {
        kActivetext => 0xFFFF0000,
        kButtonborder | kActiveborder | kInactiveborder | kThreeddarkshadow | kThreedhighlight
        | kThreedlightshadow | kThreedshadow | kWindowframe => {
            if dark {
                0xFF6B6B6B
            } else {
                0xFF767676
            }
        }
        kButtonface | kButtonhighlight | kButtonshadow | kThreedface => {
            if dark {
                0xFF6B6B6B
            } else {
                0xFFEFEFEF
            }
        }
        kButtontext | kCanvastext | kCaptiontext | kInfotext | kMenutext | kWindowtext
        | kFieldtext | kText => {
            if dark {
                0xFFFFFFFF
            } else {
                0xFF000000
            }
        }
        kCanvas | kActivecaption | kAppworkspace | kBackground | kInactivecaption
        | kInfobackground | kMenu | kScrollbar | kWindow => {
            if dark {
                0xFF121212
            } else {
                0xFFFFFFFF
            }
        }
        kField => {
            if dark {
                0xFF3B3B3B
            } else {
                0xFFFFFFFF
            }
        }
        kGraytext | kInactivecaptiontext => 0xFF808080,
        // cpp: LayoutTheme's platform defaults. Embeddings may replace these
        // through a platform LayoutTheme owner; the generic translated path
        // must still retain a typed color when no platform owner is installed.
        kInternalSpellingErrorColor => 0xFFFF0000,
        kInternalGrammarErrorColor => 0xFFC0C0C0,
        kLinktext => {
            if dark {
                0xFF9E9EFF
            } else {
                0xFF0000EE
            }
        }
        kMark => 0xFFFFFF00,
        kMarktext => 0xFF000000,
        kVisitedtext => {
            if dark {
                0xFFD0ADF0
            } else {
                0xFF551A8B
            }
        }
        _ => return None,
    };
    Some(foundation::Color::FromRGBA32(rgba))
}

/// LayoutTheme::FocusRingColor (layout_theme.cc:907-916). With
/// FocusRingRespectExplicitOutlineColorInDarkMode (stable,
/// runtime_enabled_features.json5:3183-3184) a dark used scheme gets
/// #EEEEEE; otherwise the embedder's custom focus ring color, which Chrome's
/// renderer preferences set per platform (chrome/browser/
/// renderer_preferences_util.cc:118-119: #005FCC on macOS, #101010
/// elsewhere) and WebViewImpl::SetRendererPreferences installs
/// (web_view_impl.cc:3804-3806).
pub fn FocusRingColor(scheme: ColorScheme, focus_ring: u32) -> foundation::Color {
    foundation::Color::FromRGBA32(if scheme == ColorScheme::kDark {
        0xFFEEEEEE
    } else {
        focus_ring
    })
}

/// The CSS system color ids of the page's ui::ColorProvider that
/// LayoutTheme::SystemColorFromColorProvider reads.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy)]
enum DefaultCssSystemColorId {
    kColorCssSystemActiveText,
    kColorCssSystemBtnFace,
    kColorCssSystemBtnText,
    kColorCssSystemField,
    kColorCssSystemFieldText,
    kColorCssSystemGrayText,
    kColorCssSystemLinkText,
    kColorCssSystemVisitedText,
    kColorCssSystemWindow,
    kColorCssSystemWindowText,
}

// cpp: ui/color/color_provider_utils.cc:592-628
// CompleteDefaultCssSystemColorDefinition, the CSS system colors of the
// page's light and dark color providers when forced colors is kNone
// (css_system_color_mixer.cc:111-121 AddCssSystemColorMixer). The Windows
// MapNativeColorsToCssSystemColors overlay (css_system_color_mixer_win.cc:
// 14-35, light mode only) replaces these with GetSysColor values; Rechrom has
// no platform channel for those native colors yet, so the default definition
// stands for every platform.
fn ColorProviderCssSystemColor(id: DefaultCssSystemColorId, scheme: ColorScheme) -> u32 {
    use DefaultCssSystemColorId::*;
    let dark = scheme == ColorScheme::kDark;
    match id {
        kColorCssSystemActiveText => 0xFFFF0000,
        kColorCssSystemGrayText => 0xFF808080,
        kColorCssSystemBtnFace => if dark { 0xFF6B6B6B } else { 0xFFEFEFEF },
        kColorCssSystemBtnText => if dark { 0xFFFFFFFF } else { 0xFF000000 },
        kColorCssSystemField => if dark { 0xFF3B3B3B } else { 0xFFFFFFFF },
        kColorCssSystemFieldText => if dark { 0xFFFFFFFF } else { 0xFF000000 },
        kColorCssSystemWindow => if dark { 0xFF121212 } else { 0xFFFFFFFF },
        kColorCssSystemWindowText => if dark { 0xFFFFFFFF } else { 0xFF000000 },
        kColorCssSystemLinkText => if dark { 0xFF9E9EFF } else { 0xFF0000EE },
        kColorCssSystemVisitedText => if dark { 0xFFD0ADF0 } else { 0xFF551A8B },
    }
}

// cpp: layout_theme.cc:614-624 LayoutTheme::SystemColor and 774-855
// SystemColorFromColorProvider. Outside web tests Chromium always resolves a
// system color through the page's color provider
// (Page::GetColorProviderForPainting), which maps ButtonBorder and its
// deprecated aliases to kColorCssSystemBtnText, not to DefaultSystemColor's
// #767676. Keywords the provider does not name fall through to
// DefaultSystemColor. kHighlight (SystemHighlightFromColorProvider) and the
// selection, search and marker colors are resolved by their own owners.
fn SystemColorFromDefaultColorProvider(keyword: CSSValueID, scheme: ColorScheme) -> Option<foundation::Color> {
    use CSSValueID::*;
    use DefaultCssSystemColorId::*;
    let id = match keyword {
        kActivetext => kColorCssSystemActiveText,
        kButtonface | kButtonhighlight | kButtonshadow | kThreedface => kColorCssSystemBtnFace,
        kButtonborder | kButtontext | kActiveborder | kInactiveborder | kThreeddarkshadow
        | kThreedhighlight | kThreedlightshadow | kThreedshadow | kWindowframe => {
            kColorCssSystemBtnText
        }
        kField => kColorCssSystemField,
        kFieldtext => kColorCssSystemFieldText,
        kGraytext => kColorCssSystemGrayText,
        kLinktext => kColorCssSystemLinkText,
        kVisitedtext => kColorCssSystemVisitedText,
        // CSSActiveCaptionMapsToCanvas is stable at this revision
        // (runtime_enabled_features.json5), so ActiveCaption reads Window.
        kCanvas | kActivecaption | kAppworkspace | kBackground | kInactivecaption
        | kInfobackground | kMenu | kScrollbar | kWindow => kColorCssSystemWindow,
        kCanvastext | kCaptiontext | kInfotext | kMenutext | kWindowtext => {
            kColorCssSystemWindowText
        }
        _ => return DefaultForcedSystemColor(keyword, scheme),
    };
    Some(foundation::Color::FromRGBA32(ColorProviderCssSystemColor(id, scheme)))
}

pub fn ResolveSystemColor(
    color: &StyleColor,
    scheme: ColorScheme,
    system_colors: SystemColorContext,
) -> Option<StyleColor> {
    // The initial internal forced colors may already contain a resolved
    // numeric value while retaining their system keyword. Chromium's member
    // implementation deliberately reads `color_keyword_` directly here.
    let keyword = color.GetSystemColorKeywordForResolution();
    // cpp: layout_theme.cc:614-624 LayoutTheme::SystemColor: the page's
    // ColorProvider, with the Windows native overlay when the platform
    // supplied it, else the provider's default CSS system colors.
    let resolved = match system_colors.native_system_colors.as_ref() {
        Some(native) => SystemColorFromColorProvider(keyword, scheme, native)?,
        None => SystemColorFromDefaultColorProvider(keyword, scheme)?,
    };
    Some(StyleColor::from_color_and_keyword(resolved, keyword))
}
