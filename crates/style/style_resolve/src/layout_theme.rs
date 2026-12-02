// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! LayoutTheme system colors consumed by StyleCascade when it applies a
//! system-color keyword (longhands_custom.cc Color::ApplyValue) and by the
//! forced-colors adjustment.
#![allow(non_snake_case)]

use foundation::CSSValueID;
use layout_style::css::style_color::StyleColor;
use layout_style::style::color_scheme::mojom::blink::ColorScheme;

/// Document/platform system-color state consumed by Chromium's forced-colors
/// adjustment. No platform LayoutTheme color owner is wired yet (the former
/// resolver trait had no implementation), so resolution uses the defaults
/// below.
#[derive(Clone, Copy, Default)]
pub struct SystemColorContext;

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

pub fn ResolveSystemColor(
    color: &StyleColor,
    scheme: ColorScheme,
    _system_colors: SystemColorContext,
) -> Option<StyleColor> {
    // The initial internal forced colors may already contain a resolved
    // numeric value while retaining their system keyword. Chromium's member
    // implementation deliberately reads `color_keyword_` directly here.
    let keyword = color.GetSystemColorKeywordForResolution();
    let resolved = DefaultForcedSystemColor(keyword, scheme)?;
    Some(StyleColor::from_color_and_keyword(resolved, keyword))
}

