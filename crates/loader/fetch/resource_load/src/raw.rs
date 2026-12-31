//! A raw client keeps the original transfer alive.
use crate::{ResourceLoadStatus, ResourceLoader};
use std::sync::Arc;
use url_loader::URLRequest;

/// Source Resource object identity/status, not a URL callback or image client.
pub struct RawResource {
    loader: ResourceLoader,
}
impl RawResource {
    /// A client of an admitted transfer. The fetch engine keeps polling the
    /// original loader and retiring its quota even if this client goes away.
    pub fn FromLoader(loader: &ResourceLoader) -> Self {
        Self {
            loader: ResourceLoader::FromShared(loader.Shared()),
        }
    }

    pub fn Identity(&self) -> u64 {
        self.loader.Identity()
    }
    pub fn Request(&self) -> Option<Arc<URLRequest>> {
        self.loader.Request()
    }
    pub fn RegisterCancellationClient(
        &self,
        client: &std::rc::Rc<dyn crate::ResourceCancellationClient>,
    ) {
        self.loader.RegisterCancellationClient(client);
    }
    pub fn UnregisterCancellationClient(
        &self,
        client: &std::rc::Rc<dyn crate::ResourceCancellationClient>,
    ) {
        self.loader.UnregisterCancellationClient(client);
    }
    pub fn GetStatus(&self) -> ResourceLoadStatus {
        self.loader.Status()
    }
    pub fn Error(&self) -> String {
        self.loader.Error()
    }
    /// Quota rejection happens after WillSendRequest has published the ID.
    pub fn RejectPrepared(mut loader: ResourceLoader, reason: &str) -> Self {
        loader.FailPrepared(reason);
        Self { loader }
    }

    pub fn FailedWithRequest(request: URLRequest, reason: impl ToString) -> Self {
        let mut loader = ResourceLoader::Prepare(&request);
        let reason = reason.to_string();
        loader.FailPrepared(&reason);
        browser_tracing::instant_with_text(
            "resource",
            "RawResourceAdmissionRejected",
            &reason,
            &[("resource_id", loader.Identity() as f64)],
        );
        Self { loader }
    }
    pub fn Failed(reason: impl ToString) -> Self {
        Self {
            loader: ResourceLoader::Failed(reason),
        }
    }
}
