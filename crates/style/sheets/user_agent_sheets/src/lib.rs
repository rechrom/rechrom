// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink CSSDefaultStyleSheets: the user-agent default sheets the StyleEngine
//! owns and selects per Document (css_default_style_sheets.cc), plus the
//! modules MediaControlsResourceLoader UA sheet.
#![allow(non_snake_case)]

use cssom::{CSSStyleSheet, CSSUserAgentStyleSheetRole, StyleSheetAllocators};
use std::{cell::OnceCell, rc::Rc};
use style_contracts::style_document::StyleDocument;
use style_sheets::style_sheet_projection::ParseUserAgentCSSIn;

// Exact resource bytes from Chromium commit
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15. CSSDefaultStyleSheets owns
// distinct HTML, HTML-quirks, forced-colors, marker, overscroll, fullscreen, SVG and
// MathML default RuleSets; all eight cross the existing
// CSSStyleSheet/StyleEngine boundary with typed
// UA-role provenance.
// Each resource stays independently linkable. Decode only on the cache
// miss that parses this sheet. No second copy survives parsing.
struct Sheet {
    bytes: &'static [u8],
    len: usize,
}

include!(concat!(env!("OUT_DIR"), "/ua_sheets.rs"));

impl Sheet {
    fn append_to(&self, out: &mut Vec<u8>) {
        out.reserve(self.len);
        for &code in self.bytes {
            if code.is_ascii() {
                out.push(code);
            } else {
                out.extend_from_slice(PHRASES[usize::from(code - 128)]);
            }
        }
    }

    fn text(&self) -> String {
        let mut bytes = Vec::new();
        self.append_to(&mut bytes);
        String::from_utf8(bytes).expect("built-in CSS is UTF-8")
    }
}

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
fn FlattenImages(mut out: String) -> String {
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
    let rules = FlattenImages(HTML.text());
    if !foundation::RuntimeEnabledFeatures::InputMultipleFieldsUIEnabled() {
        return rules;
    }
    // LayoutTheme::ExtraDefaultStyleSheet (layout_theme.cc:347-354).
    let mut rules = rules.into_bytes();
    INPUT_MULTIPLE_FIELDS.append_to(&mut rules);
    String::from_utf8(rules).expect("built-in CSS is UTF-8")
}

// Source: modules/media_controls/media_controls_resource_loader.cc:17-22,83-101.
struct MediaControlsResourceLoader;
impl MediaControlsResourceLoader {
    fn GetUAStyleSheet(&self, mobile: bool, owners: &StyleSheetAllocators) -> CSSStyleSheet {
        let mut source = Vec::with_capacity(
            MEDIA_CONTROLS.len
                + if mobile {
                    MEDIA_CONTROLS_ANDROID.len
                } else {
                    0
                }
                + MEDIA_INTERSTITIALS.len,
        );
        MEDIA_CONTROLS.append_to(&mut source);
        if mobile {
            MEDIA_CONTROLS_ANDROID.append_to(&mut source);
        }
        MEDIA_INTERSTITIALS.append_to(&mut source);
        let source = String::from_utf8(source).expect("built-in CSS is UTF-8");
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
            parse(&QUIRKS.text(), kHTMLQuirks),
            parse(&FORCED_COLORS.text(), kForcedColors),
            parse(&MARKER.text(), kMarker),
            parse(&OVERSCROLL.text(), kOverscroll),
            parse(&FULLSCREEN.text(), kFullscreen),
        ];
        if foundation::WEB_MODULES.svg.is_some() {
            sheets.push(parse(&SVG.text(), kSVG));
        }
        sheets.push(parse(&MATHML.text(), kMathML));
        sheets
    }
}

/// Lend the ordered UA prefix. Return the same owners while it is unchanged.
/// A shared instance can still serve other documents after a detach.
// Kept: CSSDefaultStyleSheets embedder service, default impl in user_agent_sheets.
pub trait IUserAgentStyleSheetEngine {
    fn ForDocument(&self, document: &StyleDocument, mobile_controls: bool) -> &[Rc<CSSStyleSheet>];
    fn DidDetach(&self, _document: style_contracts::Node) {}
}

/// Assembly may precede the renderer allocator. Bind to its shared cache
/// only when a document first asks for styles.
#[derive(Default)]
pub struct UserAgentStyleSheetEngine {
    cache: OnceCell<Rc<SheetCache>>,
}

impl IUserAgentStyleSheetEngine for UserAgentStyleSheetEngine {
    // cpp: browser/user_agent_styles.cc:49-52. The media loader is used only
    // for a real media element, independently of the controls attribute.
    fn ForDocument(&self, document: &StyleDocument, mobile_controls: bool) -> &[Rc<CSSStyleSheet>] {
        let cache = self.cache.get_or_init(|| {
            CACHE.with(|slot| {
                slot.get_or_init(|| SheetCache::new(Default::default()))
                    .clone()
            })
        });
        let defaults = cache.sheets.first().map_or(&[][..], |slot| {
            slot.get_or_init(|| cache.ParseDefaults()).as_slice()
        });
        let Some(media) = cache.media.first() else {
            return defaults;
        };
        if !document
            .Query(document.Root())
            .DocumentInfo()
            .has_media_elements
        {
            return defaults;
        }
        let mobile =
            mobile_controls || foundation::RuntimeEnabledFeatures::MobileLayoutThemeEnabled();
        media[usize::from(mobile)].get_or_init(|| {
            let mut sheets = defaults.to_vec();
            sheets.push(Rc::new(
                MediaControlsResourceLoader.GetUAStyleSheet(mobile, &cache.owners),
            ));
            sheets
        })
    }
}
