//! Browser assembly only. An engine receives its own registrations, never
//! this set or a list of feature names. Platform services stay with the host.
use crate::{page::WorkerThreadHost, BrowserContext, WebApiFeature, WebApiFeatures};
use javascript::{RuntimeOptions, ScriptRuntimeProvider};
use loader::network::URLWakeCallback;
use std::sync::Arc;

pub trait WebFeature {
    fn install(self, features: &mut WebFeatures);
}

/// An API-only module needs no browser-specific adapter.
impl<T: WebApiFeature> WebFeature for T {
    fn install(self, features: &mut WebFeatures) {
        features.web_api.register(self);
    }
}

/// The profile selects a factory. Only the Page knows its document wake
/// and the time zone of the platform serving that Page.
pub type WorkerThreadFactory = fn(
    &BrowserContext,
    Arc<dyn ScriptRuntimeProvider>,
    RuntimeOptions,
    URLWakeCallback,
) -> Arc<dyn WorkerThreadHost>;

/// The factory runs on the worker thread. Returning None deliberately
/// disables transport for that worker, without an HTTP fallback.
pub type WorkerTransportFactory = fn(
    &loader::network::DefaultURLLoaderOptions,
) -> Option<Box<dyn loader::fetch::xhr_transport::XMLHttpRequestTransport>>;

#[derive(Clone)]
pub struct WebFeatures {
    pub web_api: WebApiFeatures,
    pub worker_threads: Option<WorkerThreadFactory>,
    pub worker_transport: WorkerTransportFactory,
}

impl Default for WebFeatures {
    fn default() -> Self {
        Self {
            web_api: Default::default(),
            worker_threads: None,
            worker_transport: |options| {
                loader::fetch::xhr_transport::CreateHTTPXMLHttpRequestTransport(options).ok()
            },
        }
    }
}

impl WebFeatures {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, feature: impl WebFeature) -> Self {
        feature.install(&mut self);
        self
    }
}

/// The Window constructor and the script runtime's thread service must be
/// selected together. The factory comes from the embedding.
pub struct DedicatedWorker(pub WorkerThreadFactory);

impl WebFeature for DedicatedWorker {
    fn install(self, features: &mut WebFeatures) {
        features.web_api.register(webapi::modules::Worker);
        features.worker_threads = Some(self.0);
    }
}
