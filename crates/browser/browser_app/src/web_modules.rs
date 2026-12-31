//! Application presets. Custom embedders can compose the same modules
//! directly, without reaching the full preset in the final link.
pub use browser::web_modules::*;
use browser::WebFeatures;

/// Standard thread service, using the embedding's transport, fonts and wake.
pub fn dedicated_worker() -> DedicatedWorker {
    DedicatedWorker(crate::worker_threads::create)
}

pub fn full(profile: Option<&std::path::Path>) -> WebFeatures {
    let mut features = full_services(profile);
    features.web_api.register(foundation::WEB_MODULES.api);
    features
}

/// The full preset's services before the embedding installs its IDL modules.
pub fn full_services(profile: Option<&std::path::Path>) -> WebFeatures {
    WebFeatures::new()
        .with(WebGPU)
        .with(WebGL)
        .with(IndexedDB::new(profile))
        .with(WebAudio)
        .with(dedicated_worker())
}

/// Register the embedding's selected IDL families without the full preset's
/// GPU, database, audio or worker services.
pub fn selected(profile: Option<&std::path::Path>) -> WebFeatures {
    let mut features = minimal(profile);
    features.web_api.register(foundation::WEB_MODULES.api);
    features
}

pub fn minimal(_: Option<&std::path::Path>) -> WebFeatures {
    WebFeatures::new()
}
