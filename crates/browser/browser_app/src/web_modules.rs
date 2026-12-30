//! Application presets. Custom embedders can compose the same modules
//! directly, without reaching the full preset in the final link.
pub use browser::web_modules::*;
use browser::WebFeatures;

/// Standard thread service, using the embedding's transport, fonts and wake.
pub fn dedicated_worker() -> DedicatedWorker {
    DedicatedWorker(crate::worker_threads::create)
}

pub fn full(profile: Option<&std::path::Path>) -> WebFeatures {
    let mut features = WebFeatures::new()
        .with(WebGPU)
        .with(WebGL)
        .with(IndexedDB::new(profile))
        .with(WebAudio)
        .with(dedicated_worker());
    if PerformanceTimeline::AVAILABLE {
        features.web_api.register(PerformanceTimeline);
    }
    if StreamPipes::AVAILABLE {
        features.web_api.register(StreamPipes);
    }
    if DOMGeometry::AVAILABLE {
        features.web_api.register(DOMGeometry);
    }
    if SVGDOM::AVAILABLE {
        features.web_api.register(SVGDOM);
    }
    if Canvas2D::AVAILABLE {
        features.web_api.register(Canvas2D);
    }
    if HTMLMedia::AVAILABLE {
        features.web_api.register(HTMLMedia);
    }
    if XPath::AVAILABLE {
        features.web_api.register(XPath);
    }
    if URLPattern::AVAILABLE {
        features.web_api.register(URLPattern);
    }
    if WebAnimations::AVAILABLE {
        features.web_api.register(WebAnimations);
    }
    if FontLoading::AVAILABLE {
        features.web_api.register(FontLoading);
    }
    features
}

pub fn minimal(_: Option<&std::path::Path>) -> WebFeatures {
    WebFeatures::new()
}
