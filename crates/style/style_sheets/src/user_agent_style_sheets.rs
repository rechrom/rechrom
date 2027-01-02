// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink CSSDefaultStyleSheets: the user-agent default sheets the StyleEngine
//! owns and selects per Document (css_default_style_sheets.cc), plus the
//! modules MediaControlsResourceLoader UA sheet.
#![allow(non_snake_case)]

use crate::style_sheet_projection::ParseUserAgentCSSIn;
use cssom::{CSSStyleSheet, CSSUserAgentStyleSheetRole, StyleSheetAllocators};
use std::{cell::OnceCell, rc::Rc};

// Exact resource bytes from Chromium commit
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15. CSSDefaultStyleSheets owns
// distinct HTML, HTML-quirks, forced-colors, marker, overscroll, fullscreen, SVG and
// MathML default RuleSets; all eight cross the existing
// CSSStyleSheet/StyleEngine boundary with typed
// UA-role provenance.
const HTML_USER_AGENT_CSS: &str = include_str!("../resources/user_agent/html.css");
const HTML_QUIRKS_USER_AGENT_CSS: &str = include_str!("../resources/user_agent/quirks.css");
const FORCED_COLORS_USER_AGENT_CSS: &str =
    include_str!("../resources/user_agent/forced_colors.css");
const OVERSCROLL_USER_AGENT_CSS: &str = include_str!("../resources/user_agent/overscroll.css");
const MARKER_USER_AGENT_CSS: &str = include_str!("../resources/user_agent/marker.css");
const FULLSCREEN_USER_AGENT_CSS: &str = include_str!("../resources/user_agent/fullscreen.css");
const SVG_USER_AGENT_CSS: &str = include_str!("../resources/user_agent/svg.css");
const MATHML_USER_AGENT_CSS: &str = include_str!("../resources/user_agent/mathml.css");
// LayoutTheme::ExtraDefaultStyleSheet (layout_theme.cc:347-354): the
// multiple-fields date/time input sheet, IDR_UASTYLE_THEME_INPUT_MULTIPLE_FIELDS_CSS.
const INPUT_MULTIPLE_FIELDS_CSS: &str =
    include_str!("../resources/user_agent/input_multiple_fields.css");

// blink_resources.grd builds IDR_UASTYLE_HTML_CSS with flattenhtml="true":
// grit inlines each url(images/...) of html.css as a data: URL, so the UA
// sheet carries its images (core/html/resources/images) without a fetch.
const HTML_IMAGES: [(&str, &str); 6] = [
    (
        "calendar_icon.svg",
        include_str!("../resources/user_agent/images/calendar_icon.svg"),
    ),
    (
        "calendar_icon_white.svg",
        include_str!("../resources/user_agent/images/calendar_icon_white.svg"),
    ),
    (
        "password_reveal_off.svg",
        include_str!("../resources/user_agent/images/password_reveal_off.svg"),
    ),
    (
        "password_reveal_on.svg",
        include_str!("../resources/user_agent/images/password_reveal_on.svg"),
    ),
    (
        "time_icon.svg",
        include_str!("../resources/user_agent/images/time_icon.svg"),
    ),
    (
        "time_icon_white.svg",
        include_str!("../resources/user_agent/images/time_icon_white.svg"),
    ),
];
fn Base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let value = chunk
            .iter()
            .enumerate()
            .fold(0u32, |v, (i, b)| v | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[((value >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}
fn FlattenImages(css: &str) -> String {
    let mut out = css.to_owned();
    for (name, svg) in HTML_IMAGES {
        let replacement = if foundation::WEB_MODULES.svg.is_some() {
            format!(
                "url(\"data:image/svg+xml;base64,{}\")",
                Base64(svg.as_bytes())
            )
        } else {
            "none".to_owned()
        };
        out = out.replace(&format!("url(images/{name})"), &replacement);
    }
    out
}

// CSSDefaultStyleSheets::CSSDefaultStyleSheets (css_default_style_sheets.cc:
// 117-122): the strict-mode default rules are html.css followed by
// LayoutTheme::ExtraDefaultStyleSheet(), parsed as one UA sheet.
fn DefaultRules() -> String {
    let mut rules = FlattenImages(HTML_USER_AGENT_CSS);
    if foundation::RuntimeEnabledFeatures::InputMultipleFieldsUIEnabled() {
        rules.push_str(INPUT_MULTIPLE_FIELDS_CSS);
    }
    rules
}

// Source: modules/media_controls/media_controls_resource_loader.cc:17-22,83-101.
const MEDIA_CONTROLS_CSS: &str = include_str!("../resources/user_agent/media_controls.css");
const MEDIA_CONTROLS_ANDROID_CSS: &str =
    include_str!("../resources/user_agent/media_controls_android.css");
const MEDIA_INTERSTITIALS_CSS: &str =
    include_str!("../resources/user_agent/media_interstitials.css");
struct MediaControlsResourceLoader;
impl MediaControlsResourceLoader {
    fn GetUAStyleSheet(&self, mobile: bool, owners: &StyleSheetAllocators) -> CSSStyleSheet {
        let mut source = String::from(MEDIA_CONTROLS_CSS);
        if mobile {
            source.push_str(MEDIA_CONTROLS_ANDROID_CSS);
        }
        source.push_str(MEDIA_INTERSTITIALS_CSS);
        ParseUserAgentCSSIn(&source, CSSUserAgentStyleSheetRole::kMediaControls, owners)
    }
}

// cpp: browser/user_agent_styles.h:14-25, css_default_style_sheets.cc:76-81.
// The renderer owns one non-Send cache. Only this cache's own resources
// use its allocator. Author sheets always take their Document's handles.
struct SheetCache {
    owners: StyleSheetAllocators,
    sheets: style_model::css_module_storage!(UserAgent, OnceCell<Vec<Rc<CSSStyleSheet>>>),
    media: style_model::css_module_storage!(MediaControls, [OnceCell<Vec<Rc<CSSStyleSheet>>>; 2]),
}

thread_local! {
    static CACHE: OnceCell<Rc<SheetCache>> = const { OnceCell::new() };
}

/// Bind the shared cache when the renderer is created, before its first Page.
/// Parsing stays lazy, including the mobile and desktop media variants.
pub fn InitializeUserAgentStyleSheets(owner: memory_allocator::MemoryAllocator) {
    CACHE.with(|cache| {
        assert!(
            cache
                .set(SheetCache::new(StyleSheetAllocators::new(owner)))
                .is_ok(),
            "user-agent stylesheet cache already initialized"
        );
    });
}

impl SheetCache {
    fn new(owners: StyleSheetAllocators) -> Rc<Self> {
        Rc::new(Self {
            owners,
            sheets: Default::default(),
            media: Default::default(),
        })
    }

    fn ParseDefaults(&self) -> Vec<Rc<CSSStyleSheet>> {
        use CSSUserAgentStyleSheetRole::*;
        let parse = |text: &str, role| Rc::new(ParseUserAgentCSSIn(text, role, &self.owners));
        let mut sheets = vec![
            parse(&DefaultRules(), kHTML),
            parse(HTML_QUIRKS_USER_AGENT_CSS, kHTMLQuirks),
            parse(FORCED_COLORS_USER_AGENT_CSS, kForcedColors),
            parse(MARKER_USER_AGENT_CSS, kMarker),
            parse(OVERSCROLL_USER_AGENT_CSS, kOverscroll),
            parse(FULLSCREEN_USER_AGENT_CSS, kFullscreen),
        ];
        if foundation::WEB_MODULES.svg.is_some() {
            sheets.push(parse(SVG_USER_AGENT_CSS, kSVG));
        }
        sheets.push(parse(MATHML_USER_AGENT_CSS, kMathML));
        sheets
    }
}

pub struct UserAgentStyleSheets(Rc<SheetCache>);

impl UserAgentStyleSheets {
    pub fn new() -> Self {
        Self(CACHE.with(|cache| {
            cache
                .get_or_init(|| SheetCache::new(Default::default()))
                .clone()
        }))
    }

    // cpp: browser/user_agent_styles.cc:49-52. The media loader is used only
    // for a real media element, independently of the controls attribute.
    pub fn ForDocument(
        &self,
        document: &style_contracts::style_document::StyleDocument,
        mobile_controls: bool,
    ) -> &[Rc<CSSStyleSheet>] {
        let defaults = self.0.sheets.first().map_or(&[][..], |slot| {
            slot.get_or_init(|| self.0.ParseDefaults()).as_slice()
        });
        let Some(media) = self.0.media.first() else {
            return defaults;
        };
        if !document.Query(document.Root()).DocumentInfo().has_media_elements {
            return defaults;
        }
        let mobile =
            mobile_controls || foundation::RuntimeEnabledFeatures::MobileLayoutThemeEnabled();
        media[usize::from(mobile)].get_or_init(|| {
            let mut sheets = defaults.to_vec();
            sheets.push(Rc::new(
                MediaControlsResourceLoader.GetUAStyleSheet(mobile, &self.0.owners),
            ));
            sheets
        })
    }
}
