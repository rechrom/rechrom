// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink CSSDefaultStyleSheets: the user-agent default sheets the StyleEngine
//! owns and selects per Document (css_default_style_sheets.cc), plus the
//! modules MediaControlsResourceLoader UA sheet.
#![allow(non_snake_case)]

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
    sheets_: Rc<Vec<Rc<CSSStyleSheet>>>,
    media_sheets_: [OnceCell<Rc<Vec<Rc<CSSStyleSheet>>>>; 2],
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
        ParseUserAgentCSS(HTML_USER_AGENT_CSS),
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
        ParseUserAgentCSSWithRole(SVG_USER_AGENT_CSS, CSSUserAgentStyleSheetRole::kSVG),
        ParseUserAgentCSSWithRole(MATHML_USER_AGENT_CSS, CSSUserAgentStyleSheetRole::kMathML),
    ].into_iter().map(Rc::new).collect());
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
        Self::InjectMediaControlsUAStyleSheet();
        Self {
            sheets_: SHEETS.with(Clone::clone),
            media_sheets_: Default::default(),
        }
    }

    // cpp: browser/user_agent_styles.cc:49-52
    pub fn ForDocument(&self, document: &dom::Document, mobile_controls: bool) -> &[Rc<CSSStyleSheet>] {
        if !document.HasMediaElementsForStyle() {
            return self.sheets_.as_slice();
        }
        let mobile = mobile_controls || foundation::RuntimeEnabledFeatures::MobileLayoutThemeEnabled();
        let index = usize::from(mobile);
        self.media_sheets_[index]
            .get_or_init(|| {
                MEDIA_SHEETS.with(|owner| {
                    owner[index]
                        .get_or_init(|| {
                            let mut sheets = self.sheets_.as_ref().clone();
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
