// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink CSSDefaultStyleSheets: the user-agent default sheets the StyleEngine
//! owns and selects per Document (css_default_style_sheets.cc), plus the
//! modules MediaControlsResourceLoader UA sheet.
#![allow(non_snake_case)]

use style_model::css_registry::{CSSModule, CSS_REGISTRY};
use crate::{ParseUserAgentCSS, ParseUserAgentCSSWithRole};
use cssom::{CSSStyleSheet, CSSUserAgentStyleSheetRole};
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
    ("calendar_icon.svg", include_str!("../resources/user_agent/images/calendar_icon.svg")),
    (
        "calendar_icon_white.svg",
        include_str!("../resources/user_agent/images/calendar_icon_white.svg"),
    ),
    ("password_reveal_off.svg", include_str!("../resources/user_agent/images/password_reveal_off.svg")),
    ("password_reveal_on.svg", include_str!("../resources/user_agent/images/password_reveal_on.svg")),
    ("time_icon.svg", include_str!("../resources/user_agent/images/time_icon.svg")),
    ("time_icon_white.svg", include_str!("../resources/user_agent/images/time_icon_white.svg")),
];
fn Base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let value = chunk.iter().enumerate().fold(0u32, |v, (i, b)| v | (u32::from(*b) << (16 - 8 * i)));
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
            format!("url(\"data:image/svg+xml;base64,{}\")", Base64(svg.as_bytes()))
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
    fn GetUAStyleSheet(&self, mobile: bool) -> CSSStyleSheet {
        let mut source = String::from(MEDIA_CONTROLS_CSS);
        if mobile {
            source.push_str(MEDIA_CONTROLS_ANDROID_CSS);
        }
        source.push_str(MEDIA_INTERSTITIALS_CSS);
        ParseUserAgentCSSWithRole(&source, CSSUserAgentStyleSheetRole::kMediaControls)
    }
}

// cpp: browser/user_agent_styles.h:14-25
pub struct UserAgentStyleSheets {
    sheets_: style_model::css_module_storage!(UserAgent, Rc<Vec<Rc<CSSStyleSheet>>>),
    media_sheets_: style_model::css_module_storage!(MediaControls, [OnceCell<Rc<Vec<Rc<CSSStyleSheet>>>>; 2]),
}

thread_local! {
    static MEDIA_LOADER: OnceCell<MediaControlsResourceLoader> = const { OnceCell::new() };
    // Two Pages on one thread may use different media controls.
    static MEDIA_SHEETS: [OnceCell<Rc<Vec<Rc<CSSStyleSheet>>>>; 2] =
        const { [OnceCell::new(), OnceCell::new()] };
    // Blink's StyleSheetContents and CSSStyleSheet live on the document/style
    // thread. Keep one parsed UA owner per thread and cheaply clone its Rc
    // backing into each StyleEngine instead of requiring CSSOM to be Sync.
    static SHEETS: Rc<Vec<Rc<CSSStyleSheet>>> = Rc::new(vec![
        ParseUserAgentCSS(&DefaultRules()),
        ParseUserAgentCSSWithRole(
            HTML_QUIRKS_USER_AGENT_CSS,
            CSSUserAgentStyleSheetRole::kHTMLQuirks,
        ),
        ParseUserAgentCSSWithRole(
            FORCED_COLORS_USER_AGENT_CSS,
            CSSUserAgentStyleSheetRole::kForcedColors,
        ),
        ParseUserAgentCSSWithRole(MARKER_USER_AGENT_CSS, CSSUserAgentStyleSheetRole::kMarker),
        ParseUserAgentCSSWithRole(OVERSCROLL_USER_AGENT_CSS, CSSUserAgentStyleSheetRole::kOverscroll),
        ParseUserAgentCSSWithRole(
            FULLSCREEN_USER_AGENT_CSS,
            CSSUserAgentStyleSheetRole::kFullscreen,
        ),
    ].into_iter()
        .chain(foundation::WEB_MODULES.svg.is_some().then(|| {
            ParseUserAgentCSSWithRole(SVG_USER_AGENT_CSS, CSSUserAgentStyleSheetRole::kSVG)
        }))
        .chain([ParseUserAgentCSSWithRole(MATHML_USER_AGENT_CSS, CSSUserAgentStyleSheetRole::kMathML)])
        .map(Rc::new).collect());
}

impl UserAgentStyleSheets {
    // Source: MediaControlsResourceLoader::InjectMediaControlsUAStyleSheet,
    // cc:95-104. Installation is distinct from lazy parse on the first media.
    fn InjectMediaControlsUAStyleSheet() {
        MEDIA_LOADER.with(|loader| {
            loader.get_or_init(|| MediaControlsResourceLoader);
        });
    }

    // cpp: browser/user_agent_styles.cc:46-47
    pub fn new() -> Self {
        // CSSDefaultStyleSheets::EnsureDefaultStyleSheetsForElement selects
        // this modules resource for every video/audio, independently of the
        // controls attribute or a MediaControls widget. The same sheet owns
        // caption container and ::cue defaults (mediaControls.css:1322-1419).
        // Admit the product's loader capability here; parsing remains lazy at
        // the first real media element, below.
        if CSS_REGISTRY.Contains(CSSModule::MediaControls) {
            Self::InjectMediaControlsUAStyleSheet();
        }
        Self {
            sheets_: std::array::from_fn(|_| SHEETS.with(Clone::clone)),
            media_sheets_: Default::default(),
        }
    }

    // cpp: browser/user_agent_styles.cc:49-52
    pub fn ForDocument(&self, document: &dom::Document, mobile_controls: bool) -> &[Rc<CSSStyleSheet>] {
        let defaults = self.sheets_.first().map_or(&[][..], |sheets| sheets.as_slice());
        let Some(media) = self.media_sheets_.first() else {
            return defaults;
        };
        if !document.HasMediaElementsForStyle() {
            return defaults;
        }
        let mobile = mobile_controls || foundation::RuntimeEnabledFeatures::MobileLayoutThemeEnabled();
        let index = usize::from(mobile);
        media[index]
            .get_or_init(|| {
                MEDIA_SHEETS.with(|owner| {
                    owner[index]
                        .get_or_init(|| {
                            let mut sheets = defaults.to_vec();
                            sheets.push(Rc::new(MEDIA_LOADER.with(|loader| {
                                loader
                                    .get()
                                    .expect("installed modules UA loader")
                                    .GetUAStyleSheet(mobile)
                            })));
                            Rc::new(sheets)
                        })
                        .clone()
                })
            })
            .as_slice()
    }
}
