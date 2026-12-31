//! Optional Blink modules. Only the embedding chooses a preset or individual
//! factories. No registration via statics, constructors or a global inventory.
use crate::features::{LocalObject, WindowSupplement, WindowWrapperStore};
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostCall, HostContinuation, HostOperation, HostResult, HostValue,
};
use std::rc::Rc;
use webapi_bindings::wrapper_store::{NativeObjectStore, WrapperStore};

mod audio;
mod canvas_api;
mod database;
mod gpu;
mod html_media;
mod webgl;
mod worker;

pub use crate::{WebApiFeature, WebApiFeatures, WebApiRegistry};
pub use audio::WebAudio;
pub use canvas_api::{Canvas2D, CanvasEncoding, ImageBitmap, ImageData, OffscreenCanvas};
pub use database::IndexedDB;
pub use gpu::WebGPU;
pub use html_media::HTMLMedia;
pub use webgl::WebGL;
pub use worker::Worker;

/// The embedding may inject any subset of the linked modules per profile.
/// Individual registrations remain available for custom combinations.
pub use foundation::WebApiModules;

/// Register the same IDL with the embedding's image encoder. Keep the
/// built-in codecs out of hosts that provide their own.
pub struct ModulesWithEncoder(pub WebApiModules, pub canvas::canvas_async_blob_creator::CanvasEncoder);

impl WebApiFeature for WebApiModules {
    fn install(self, registry: &mut WebApiRegistry) {
        ModulesWithEncoder(self, canvas::canvas_async_blob_creator::BuiltinEncoder).install(registry);
    }
}

impl WebApiFeature for ModulesWithEncoder {
    #[inline]
    fn install(self, registry: &mut WebApiRegistry) {
        // Keep the availability check outside each install call so an omitted
        // module retains neither its generated IDL nor its native factories.
        macro_rules! install {
            ($($field:ident => $module:ident),+ $(,)?) => {
                $(if $module::AVAILABLE && self.0.$field {
                    $module.install(registry);
                })+
            };
        }
        install! {
            performance_timeline => PerformanceTimeline,
            stream_pipes => StreamPipes,
            dom_geometry => DOMGeometry,
            svg_dom => SVGDOM,
            image_data => ImageData,
            image_bitmap => ImageBitmap,
            offscreen_canvas => OffscreenCanvas,
            canvas_2d => Canvas2D,
            html_media => HTMLMedia,
            xpath => XPath,
            url_pattern => URLPattern,
            web_animations => WebAnimations,
            font_loading => FontLoading,
        }
        if CanvasEncoding::AVAILABLE && self.0.canvas_encoding {
            CanvasEncoding::install_with(registry, self.1);
        }
    }
}

/// Performance entries, User Timing and observer delivery on Window.
/// High Resolution Time remains part of the core Performance object.
pub struct PerformanceTimeline;

impl PerformanceTimeline {
    pub const AVAILABLE: bool = webapi_window::performance::TIMELINE_AVAILABLE;

    pub(crate) fn installed(features: &WebApiFeatures) -> bool {
        Self::AVAILABLE && features.modules().interfaces.contains_key("PerformanceObserver")
    }
}

impl WebApiFeature for PerformanceTimeline {
    fn install(self, registry: &mut WebApiRegistry) {
        assert!(Self::AVAILABLE, "PerformanceTimeline is disabled in this build");
        registry.bindings(
            webapi_window::performance::PERFORMANCE_TIMELINE_INTERFACES,
            webapi_window::performance::PERFORMANCE_TIMELINE_BOOTSTRAP_SOURCE,
        );
        registry.bindings(&[], webapi_window::performance::PERFORMANCE_MEMBERS_BOOTSTRAP_SOURCE);
        registry.window_constructor("PerformanceMark");
        registry.window_constructor("PerformanceObserver");
    }
}

/// WritableStream, transforms and the pipe methods on the core ReadableStream.
pub struct StreamPipes;

impl StreamPipes {
    pub const AVAILABLE: bool = webapi_fetch::streams::PIPES_AVAILABLE;

    pub(crate) fn installed(features: &WebApiFeatures) -> bool {
        Self::AVAILABLE && features.modules().interfaces.contains_key("WritableStream")
    }
}

impl WebApiFeature for StreamPipes {
    fn install(self, registry: &mut WebApiRegistry) {
        assert!(Self::AVAILABLE, "StreamPipes is disabled in this build");
        registry.bindings(
            webapi_fetch::streams::STREAM_PIPES_INTERFACES,
            webapi_fetch::streams::STREAM_PIPES_BOOTSTRAP_SOURCE,
        );
        registry.bindings(&[], webapi_fetch::streams::STREAM_PIPE_MEMBERS_BOOTSTRAP_SOURCE);
    }
}

/// SVG element interfaces and animated properties. The parser owns namespaces.
pub struct SVGDOM;

impl SVGDOM {
    pub const AVAILABLE: bool = webapi_dom::svg_element::AVAILABLE;

    pub(crate) fn installed(features: &WebApiFeatures) -> bool {
        Self::AVAILABLE && features.modules().interfaces.contains_key("SVGElement")
    }
}

impl WebApiFeature for SVGDOM {
    fn install(self, registry: &mut WebApiRegistry) {
        assert!(Self::AVAILABLE, "SVGDOM is disabled in this build");
        registry.bindings(
            webapi_dom::idl::SVG_INTERFACES,
            webapi_dom::idl::SVG_BOOTSTRAP_SOURCE,
        );
    }
}

/// DOMMatrix, DOMPoint and DOMQuad. Layout rectangles stay in core.
pub struct DOMGeometry;

impl DOMGeometry {
    pub const AVAILABLE: bool = webapi_dom::geometry::AVAILABLE;

    pub fn installed(features: &WebApiFeatures) -> bool {
        Self::AVAILABLE && features.modules().interfaces.contains_key("DOMMatrix")
    }
}

impl WebApiFeature for DOMGeometry {
    fn install(self, registry: &mut WebApiRegistry) {
        assert!(Self::AVAILABLE, "DOMGeometry is disabled in this build");
        registry.bindings(
            webapi_dom::idl::DOM_GEOMETRY_INTERFACES,
            webapi_dom::idl::DOM_GEOMETRY_BOOTSTRAP_SOURCE,
        );
    }
}

pub struct XPath;

impl XPath {
    pub const AVAILABLE: bool = webapi_dom::xpath_binding::AVAILABLE;

    pub(crate) fn installed(features: &WebApiFeatures) -> bool {
        Self::AVAILABLE && features.modules().interfaces.contains_key("XPathEvaluator")
    }
}

impl WebApiFeature for XPath {
    fn install(self, registry: &mut WebApiRegistry) {
        assert!(Self::AVAILABLE, "XPath is disabled in this build");
        registry.bindings(
            webapi_dom::idl::XPATH_INTERFACES,
            webapi_dom::idl::XPATH_BOOTSTRAP_SOURCE,
        );
        registry.bindings(&[], webapi_dom::idl::XPATH_DOCUMENT_BOOTSTRAP_SOURCE);
    }
}

pub struct URLPattern;

impl URLPattern {
    pub const AVAILABLE: bool = webapi_fetch::url_pattern::AVAILABLE;

    pub(crate) fn installed(features: &WebApiFeatures) -> bool {
        Self::AVAILABLE && features.modules().interfaces.contains_key("URLPattern")
    }
}

impl WebApiFeature for URLPattern {
    fn install(self, registry: &mut WebApiRegistry) {
        assert!(Self::AVAILABLE, "URLPattern is disabled in this build");
        registry.bindings(&[], webapi_fetch::url_pattern::REGEXP_SOURCE);
        registry.bindings(
            webapi_fetch::url_pattern::URL_PATTERN_INTERFACES,
            webapi_fetch::url_pattern::URL_PATTERN_BOOTSTRAP_SOURCE,
        );
    }
}

/// Web Animations objects, their playback events and the Animatable
/// members on existing DOM prototypes form one Window capability.
pub struct WebAnimations;

impl WebAnimations {
    pub const AVAILABLE: bool = webapi_animation::WEB_ANIMATIONS_ENABLED;

    pub fn installed(features: &WebApiFeatures) -> bool {
        Self::AVAILABLE && features.modules().interfaces.contains_key("Animation")
    }
}

impl WebApiFeature for WebAnimations {
    fn install(self, registry: &mut WebApiRegistry) {
        assert!(Self::AVAILABLE, "WebAnimations is disabled in this build");
        registry.bindings(
            webapi_events::idl::WEB_ANIMATIONS_INTERFACES,
            webapi_events::idl::WEB_ANIMATIONS_BOOTSTRAP_SOURCE,
        );
        registry.bindings(
            webapi_animation::bindings::INTERFACES,
            webapi_animation::bindings::BOOTSTRAP_SOURCE,
        );
        registry.bindings(&[], webapi_dom::idl::WEB_ANIMATIONS_BOOTSTRAP_SOURCE);
    }
}

/// The CSS Font Loading API supplements Document independently of
/// stylesheet @font-face rules and the system font provider.
pub struct FontLoading;

impl FontLoading {
    pub const AVAILABLE: bool = dom::font_loading::FONT_LOADING_API;
}

impl WebApiFeature for FontLoading {
    fn install(self, registry: &mut WebApiRegistry) {
        use webapi_css::idl::{FONT_LOADING_BOOTSTRAP_SOURCE, FONT_LOADING_INTERFACES};
        assert!(Self::AVAILABLE, "FontLoading is disabled in this build");
        registry.bindings(FONT_LOADING_INTERFACES, FONT_LOADING_BOOTSTRAP_SOURCE);
        registry.readonly("Document", "fonts");
    }
}

fn attribute(call: &HostCall<'_>, interface: &str, member: &str) -> bool {
    call.receiver == 0
        && call.operation == HostOperation::kCall
        && call.member == "__domAttributeGetter"
        && matches!(call.arguments,[_,HostValue::String(i),HostValue::String(m),..] if i==interface && m==member)
}
