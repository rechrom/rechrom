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
/// (web_view_impl.cc:3804-3806). Rechrom's embedding has no renderer
/// preference channel to the theme yet, so that platform value is selected
/// here, as Chrome selects it.
pub fn FocusRingColor(scheme: ColorScheme) -> foundation::Color {
    if scheme == ColorScheme::kDark {
        return foundation::Color::FromRGBA32(0xFFEEEEEE);
    }
    if cfg!(target_os = "macos") {
        foundation::Color::FromRGBA32(0xFF005FCC)
    } else {
        foundation::Color::FromRGBA32(0xFF101010)
    }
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


// ---- LayoutTheme::AdjustStyle (layout_theme.cc:84-125,194-365,485-570) ----
// Common platform-neutral theme adjustment for retained HTML form-control
// owners, run by StyleAdjuster::AdjustStyleForAppearance
// (style_adjuster.cc:1423-1458) from StyleResolver.
use crate::style_resolver_state::SupportsBaseAppearance;
use dom::persistent_document::{DOMInputType, DOMNamespace};
use dom::Document;
use style_values::{EDisplay, EInlineBlockBaselineEdge};
use layout_style::style::appearance::AppearanceValue;
use layout_style::style::computed_style::ComputedStyleBuilder;
use layout_style::style::computed_style_initial_values::ComputedStyleInitialValues;

// cpp: layout_theme.cc:84-125 AutoAppearanceFor and the concrete
// InputTypeView::AutoAppearance overrides.
pub fn AutoAppearanceFor(document: &Document, element: usize) -> Result<AppearanceValue, ()> {
    let node = document.Node(element);
    if node.Namespace() != DOMNamespace::kHTML {
        return Ok(AppearanceValue::kNone);
    }
    // layout_theme.cc:100-102: IsA<SpinButtonElement>(element). The text
    // field's UA-shadow spin button carries its constructor identity
    // (TextFieldInputType::CreateShadowSubtree).
    if document.TextFieldSpinButtonHost(element).is_some() {
        return Ok(AppearanceValue::kInnerSpinButton);
    }
    // layout_theme.cc AutoAppearanceFor: a user-agent shadow element whose id
    // is shadow_element_names::kIdSearchClearButton ("search-clear", the
    // search field's SearchFieldCancelButtonElement) is
    // kSearchFieldCancelButton, whose AdjustStyle sizes it from the font.
    if document.SearchCancelButtonHost(element).is_some() {
        return Ok(AppearanceValue::kSearchFieldCancelButton);
    }
    Ok(match node.Name() {
        "button" => AppearanceValue::kButton,
        "meter" => AppearanceValue::kMeter,
        "progress" => AppearanceValue::kProgressBar,
        "textarea" => AppearanceValue::kTextArea,
        "select" => {
            if document.SelectUsesMenuList(element) {
                AppearanceValue::kMenulist
            } else {
                AppearanceValue::kListbox
            }
        }
        "input" => match document.InputType(element).ok_or(())? {
            DOMInputType::kButton | DOMInputType::kReset | DOMInputType::kSubmit => {
                AppearanceValue::kPushButton
            }
            DOMInputType::kCheckbox => AppearanceValue::kCheckbox,
            DOMInputType::kRadio => AppearanceValue::kRadio,
            DOMInputType::kColor => AppearanceValue::kSquareButton,
            DOMInputType::kRange => AppearanceValue::kSliderHorizontal,
            DOMInputType::kSearch => AppearanceValue::kSearchField,
            DOMInputType::kEmail
            | DOMInputType::kPassword
            | DOMInputType::kTelephone
            | DOMInputType::kURL
            | DOMInputType::kText
            | DOMInputType::kNumber => AppearanceValue::kTextField,
            // cpp: multiple_fields_temporal_input_type_view.cc
            // MultipleFieldsTemporalInputTypeView::AutoAppearance returns
            // kTextField. Desktop builds (BUILDFLAG(ENABLE_INPUT_MULTIPLE_FIELDS_UI),
            // every platform but Android) give temporal inputs that view;
            // the chooser-only view is Android's.
            DOMInputType::kDate
            | DOMInputType::kDateTimeLocal
            | DOMInputType::kMonth
            | DOMInputType::kTime
            | DOMInputType::kWeek => AppearanceValue::kTextField,
            DOMInputType::kFile | DOMInputType::kHidden | DOMInputType::kImage => {
                AppearanceValue::kNone
            }
        },
        _ => AppearanceValue::kNone,
    })
}

// cpp: layout_theme.cc:194-365,485-570. Common platform-neutral theme
// adjustment for ordinary retained HTML form-control owners.
//
// `inner_spin_button_width_dip` is WebThemeEngine::GetSize(
// kPartInnerSpinButton).width() of the web NativeTheme, which
// AdjustInnerSpinButtonStyle reads (layout_theme.cc:550-563).
pub fn AdjustStyle(
    document: &Document,
    element: usize,
    builder: &mut ComputedStyleBuilder,
    inner_spin_button_width_dip: i32,
) -> Result<(), ()> {
    use AppearanceValue::*;
    let original = builder.Appearance();
    if original == kNone {
        builder.SetEffectiveAppearance(kNone);
        return Ok(());
    }
    let auto = AutoAppearanceFor(document, element)?;
    let mut appearance = if original == auto {
        original
    } else {
        match original {
            kNone
            | kMediaSlider
            | kMediaSliderThumb
            | kMediaVolumeSlider
            | kMediaVolumeSliderThumb
            | kMediaControl => original,
            kBaseSelect | kBase => {
                if SupportsBaseAppearance(document, element, original) {
                    original
                } else {
                    auto
                }
            }
            kAuto
            | kCheckbox
            | kRadio
            | kPushButton
            | kSquareButton
            | kInnerSpinButton
            | kListbox
            | kMenulist
            | kMeter
            | kProgressBar
            | kSliderHorizontal
            | kSliderThumbHorizontal
            | kSearchField
            | kSearchFieldCancelButton
            | kTextArea => auto,
            kButton => {
                if matches!(auto, kPushButton | kSquareButton) {
                    original
                } else {
                    auto
                }
            }
            kMenulistButton => {
                if auto == kMenulist {
                    original
                } else {
                    auto
                }
            }
            kSliderVertical => {
                if auto == kSliderHorizontal {
                    original
                } else {
                    auto
                }
            }
            kSliderThumbVertical => {
                if auto == kSliderThumbHorizontal {
                    original
                } else {
                    auto
                }
            }
            kTextField => {
                if document.InputType(element) == Some(DOMInputType::kSearch) {
                    original
                } else {
                    auto
                }
            }
        }
    };
    let styled = match appearance {
        kPushButton | kSquareButton | kButton | kProgressBar | kMeter => {
            builder.HasAuthorBackground() || builder.HasAuthorBorder()
        }
        kMenulist | kSearchField | kTextArea | kTextField => {
            builder.HasAuthorBackground()
                || builder.HasAuthorBorder()
                || !builder.BoxShadow().is_null()
        }
        _ => false,
    };
    if styled {
        appearance = if appearance == kMenulist {
            kMenulistButton
        } else {
            kNone
        };
    }
    builder.SetEffectiveAppearance(appearance);

    if matches!(
        builder.Display(),
        EDisplay::kInline
            | EDisplay::kInlineTable
            | EDisplay::kTableRowGroup
            | EDisplay::kTableHeaderGroup
            | EDisplay::kTableFooterGroup
            | EDisplay::kTableRow
            | EDisplay::kTableColumnGroup
            | EDisplay::kTableColumn
            | EDisplay::kTableCell
            | EDisplay::kTableCaption
    ) {
        builder.SetDisplay(EDisplay::kInlineBlock);
    } else if matches!(builder.Display(), EDisplay::kListItem | EDisplay::kTable) {
        builder.SetDisplay(EDisplay::kBlock);
    }

    match appearance {
        kCheckbox | kRadio => {
            builder.ResetPaddingTop();
            builder.ResetPaddingRight();
            builder.ResetPaddingBottom();
            builder.ResetPaddingLeft();
            builder.ResetBorderImage();
            builder.ResetBorderTopStyle();
            builder.ResetBorderTopWidth();
            builder.ResetBorderTopColor();
            builder.ResetBorderRightStyle();
            builder.ResetBorderRightWidth();
            builder.ResetBorderRightColor();
            builder.ResetBorderBottomStyle();
            builder.ResetBorderBottomWidth();
            builder.ResetBorderBottomColor();
            builder.ResetBorderLeftStyle();
            builder.ResetBorderLeftWidth();
            builder.ResetBorderLeftColor();
            builder.ResetBorderTopLeftRadius();
            builder.ResetBorderTopRightRadius();
            builder.ResetBorderBottomLeftRadius();
            builder.ResetBorderBottomRightRadius();
            builder.SetShouldIgnoreOverflowPropertyForInlineBlockBaseline();
            builder.SetInlineBlockBaselineEdge(EInlineBlockBaselineEdge::kBorderBox);
        }
        kPushButton => builder.SetLineHeight(&ComputedStyleInitialValues::InitialLineHeight()),
        kMenulist | kMenulistButton => builder.ResetLineHeight(),
        kInnerSpinButton => AdjustInnerSpinButtonStyle(builder, inner_spin_button_width_dip),
        kSliderThumbHorizontal | kSliderThumbVertical => return Err(()),
        kSearchFieldCancelButton => AdjustSearchFieldCancelButtonStyle(builder),
        _ => {}
    }

    if builder.HasBaseAppearance() && SupportsBaseAppearance(document, element, original) {
        builder.SetInBaseAppearance(true);
    }
    if builder.InBaseAppearance()
        && !builder.HasBaseAppearance()
        && (SupportsBaseAppearance(document, element, kBase)
            || SupportsBaseAppearance(document, element, kBaseSelect))
    {
        builder.SetInBaseAppearance(false);
    }
    Ok(())
}

// cpp: layout_theme_default.cc:44-47, LayoutThemeDefault::
// AdjustSearchFieldCancelButtonStyle: the cancel button's size scales with the
// font size from 9px at the 13px default control font, clamped to [5, 21].
fn AdjustSearchFieldCancelButtonStyle(builder: &mut ComputedStyleBuilder) {
    const K_DEFAULT_CONTROL_FONT_PIXEL_SIZE: f32 = 13.0;
    const K_DEFAULT_CANCEL_BUTTON_SIZE: f32 = 9.0;
    const K_MIN_CANCEL_BUTTON_SIZE: f32 = 5.0;
    const K_MAX_CANCEL_BUTTON_SIZE: f32 = 21.0;
    let font_scale = builder.FontSize() as f32 / K_DEFAULT_CONTROL_FONT_PIXEL_SIZE;
    let cancel_button_size = (K_DEFAULT_CANCEL_BUTTON_SIZE * font_scale)
        .max(K_MIN_CANCEL_BUTTON_SIZE)
        .min(K_MAX_CANCEL_BUTTON_SIZE)
        .round();
    let size = foundation::Length::Fixed(cancel_button_size);
    builder.SetWidth(&size);
    builder.SetHeight(&size);
}

// cpp: layout_theme.cc:550-563 LayoutTheme::AdjustInnerSpinButtonStyle: the
// theme part's width, zoomed, as the fixed width and min-width (height in a
// vertical writing mode).
fn AdjustInnerSpinButtonStyle(builder: &mut ComputedStyleBuilder, part_width_dip: i32) {
    let size = foundation::Length::Fixed(part_width_dip as f32 * builder.EffectiveZoom());
    if foundation::IsHorizontalWritingMode(builder.GetWritingMode()) {
        builder.SetWidth(&size);
        builder.SetMinWidth(&size);
    } else {
        builder.SetHeight(&size);
        builder.SetMinHeight(&size);
    }
}