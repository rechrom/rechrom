//! Static upper bound for the embedding. Window and worker registries can
//! select a subset. This crate has no engine dependencies so WebIDL generation
//! can use exactly the same selection as the target, even when cross compiling.
#![no_std]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SvgRendering(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct XmlParsing(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegacyFormEncoding(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WebModules {
    pub legacy_form_encoding: Option<LegacyFormEncoding>,
    pub xml: Option<XmlParsing>,
    pub svg: Option<SvgRendering>,
    pub api: WebApiModules,
}

macro_rules! modules {
    ($($field:ident: $name:literal, $env:literal;)+) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct WebApiModules {
            $(pub $field: bool,)+
        }

        impl WebModules {
            // Preserve direct Cargo selections for existing native embedders.
            const fn native() -> Self {
                let svg = enabled(option_env!("RECHROM_SVG"));
                let mut api = WebApiModules {
                    $($field: enabled(option_env!($env)),)+
                };
                api.svg_dom &= svg;
                api.canvas_2d &= api.image_data;
                api.offscreen_canvas &= api.image_bitmap;
                api.canvas_encoding &= api.offscreen_canvas;
                Self {
                    legacy_form_encoding: Some(LegacyFormEncoding(())),
                    xml: Some(XmlParsing(())),
                    svg: if svg { Some(SvgRendering(())) } else { None },
                    api,
                }
            }

            pub const fn from_names(names: &str) -> Self {
                let mut modules = Self {
                    legacy_form_encoding: None,
                    xml: None,
                    svg: None,
                    api: WebApiModules { $($field: false,)+ },
                };
                let mut rest = names.as_bytes();
                while !rest.is_empty() {
                    let mut n = 0;
                    while n < rest.len() && rest[n] != b',' {
                        n += 1;
                    }
                    let (name, tail) = rest.split_at(n);
                    match name {
                        b"legacy-form-encoding" => modules.legacy_form_encoding = Some(LegacyFormEncoding(())),
                        b"xml" => modules.xml = Some(XmlParsing(())),
                        b"svg" => modules.svg = Some(SvgRendering(())),
                        $($name => modules.api.$field = true,)+
                        _ => panic!("unknown Web module in RECHROM_WEB_MODULES"),
                    }
                    if tail.is_empty() {
                        break;
                    }
                    rest = tail.split_at(1).1;
                }
                assert!(!modules.api.svg_dom || modules.svg.is_some(), "svg-dom requires svg");
                // Dependencies of the generated IDL signatures. A custom
                // list gets the same closure as direct registry injection.
                modules.api.image_data |= modules.api.canvas_2d;
                modules.api.offscreen_canvas |= modules.api.canvas_encoding;
                modules.api.image_bitmap |= modules.api.offscreen_canvas;
                modules
            }
        }
    };
}

const fn enabled(value: Option<&str>) -> bool {
    match value {
        None => true,
        Some(value) => match value.as_bytes() {
            b"0" => false,
            b"1" => true,
            _ => panic!("Web module override must be 0 or 1"),
        },
    }
}

modules! {
    performance_timeline: b"performance-timeline", "RECHROM_WEB_PERFORMANCE_TIMELINE";
    stream_pipes: b"stream-pipes", "RECHROM_WEB_STREAM_PIPES";
    dom_geometry: b"dom-geometry", "RECHROM_WEB_DOM_GEOMETRY";
    svg_dom: b"svg-dom", "RECHROM_WEB_SVG_DOM";
    image_data: b"image-data", "RECHROM_WEB_IMAGE_DATA";
    image_bitmap: b"image-bitmap", "RECHROM_WEB_IMAGE_BITMAP";
    offscreen_canvas: b"offscreen-canvas", "RECHROM_WEB_OFFSCREEN_CANVAS";
    canvas_encoding: b"canvas-encoding", "RECHROM_WEB_CANVAS_ENCODING";
    canvas_2d: b"canvas-2d", "RECHROM_WEB_CANVAS_2D";
    html_media: b"html-media", "RECHROM_WEB_HTML_MEDIA";
    xpath: b"xpath", "RECHROM_WEB_XPATH";
    url_pattern: b"url-pattern", "RECHROM_WEB_URL_PATTERN";
    web_animations: b"web-animations", "RECHROM_WEB_ANIMATIONS";
    font_loading: b"font-loading", "RECHROM_WEB_FONT_LOADING";
}

pub const WEB_MODULES: WebModules = match option_env!("RECHROM_WEB_MODULES") {
    Some(names) => WebModules::from_names(names),
    None => WebModules::native(),
};

/// Inline SVG uses the HTML tree builder. Separate SVG documents also
/// need an XML parser for images and external references. Resolve this
/// at registration so no caller retains an unavailable decoder.
pub const SVG_DOCUMENTS: Option<SvgRendering> = match WEB_MODULES.xml {
    Some(_) => WEB_MODULES.svg,
    None => None,
};
