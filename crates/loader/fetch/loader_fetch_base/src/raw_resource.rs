//! RawResource::Fetch and ResourceFetcher's nonblocking loader ownership.
//! Chromium raw_resource.cc:65-72; resource_fetcher.cc:2755-2828,
//! 2582-2612/2683-2687. Every native raw request owns its original transfer.
use crate::{ResourceFetchContext, ResourceLoadStatus, ResourceLoader};
use weborigin::content_security_policy::{
    CSPCheckHeaderType, CSPRedirectStatus, CSPReportingDisposition, CSPRequest,
};
use std::sync::Arc;
use loader_network_base::{FetchKeepaliveRequestState, FetchMode, URLRequest};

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
/// ResourceLoadObserver receives original immutable request values, identity
/// and terminal state. It cannot mutate the fetcher's policy or transfer owner.
pub trait RawResourceObserver {
    fn DidDispatch(&self, request: &URLRequest);
    fn WillSendRequest(&self, resource_id: u64, request: &URLRequest);
    fn DidFinishLoading(&self, resource_id: u64, status: ResourceLoadStatus);
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RawRequestKind {
    OneWay,
    TextTrack,
}
impl ResourceFetchContext {
    /// Apply the Document's raw-request policy before the one-way transfer
    /// is started. Both default and supplied engines can use this admission.
    pub fn PrepareRawRequest(&self, request: URLRequest) -> Result<URLRequest, RawResource> {
        self.PrepareRawResourceRequest(request, RawRequestKind::OneWay)
    }

    /// FetchParameters owns a checked current-world PolicyContainer view.
    /// Native one-way consumers are no-cors; other modes require their source
    /// Fetch/CORS owner and are rejected here rather than silently downgraded.
    pub(crate) fn PrepareRawResourceRequest(
        &self,
        mut request: URLRequest,
        kind: RawRequestKind,
    ) -> Result<URLRequest, RawResource> {
        if let Some(fetch) = request.fetch.as_mut() {
            // Retain only the source wake slot weakly. A detached network task
            // must not retain/call the Document's scheduler callback.
            fetch.policy_effect_wake = self.wake_callback.borrow().as_ref().map(|wake| {
                let weak = Arc::downgrade(wake);
                let detached = fetch.context_detached.clone();
                Arc::new(move || {
                    if !detached.load(std::sync::atomic::Ordering::Acquire) {
                        if let Some(wake) = weak.upgrade() {
                            wake();
                        }
                    }
                }) as loader_network_base::URLWakeCallback
            });
        }
        let Some(fetch) = request.fetch.as_ref() else {
            return Err(RawResource::FailedWithRequest(
                request,
                "RawResource requires typed FetchParameters",
            ));
        };
        let observer = self.raw_observer.borrow().clone();
        if let Some(observer) = observer {
            observer.DidDispatch(&request);
        }
        browser_tracing::instant_with_text(
            "resource",
            if kind == RawRequestKind::OneWay {
                "DidDispatchPingLoader"
            } else {
                "DidDispatchTextTrack"
            },
            &request.url,
            &[("keepalive", fetch.keepalive as u8 as f64)],
        );
        if kind == RawRequestKind::OneWay {
            fetch
                .metrics
                .Record(fetch.context, FetchKeepaliveRequestState::Total, false);
        }
        if !self.active.get() {
            return Err(RawResource::FailedWithRequest(
                request,
                "raw fetch context is detached",
            ));
        }
        if kind == RawRequestKind::OneWay && fetch.mode != FetchMode::NoCors {
            return Err(RawResource::FailedWithRequest(
                request,
                "raw one-way producer requires the no-cors Fetch owner",
            ));
        }
        if kind == RawRequestKind::TextTrack
            && (fetch.keepalive
                || !matches!(fetch.mode, FetchMode::SameOrigin | FetchMode::Cors)
                || request.destination != loader_network_base::RequestDestination::kTrack
                || fetch.context != weborigin::content_security_policy::CSPRequestContext::Track)
        {
            return Err(RawResource::FailedWithRequest(
                request,
                "text track requires its same-origin/CORS request owner",
            ));
        }
        let prepared = fetch.policy.PrepareRequestURL(&request.url);
        request.url = prepared.url;
        request.upgrade_if_insecure |= prepared.upgrade_if_insecure;
        let mixed = loader_network_base::fetch_policy::CheckRawMixedContent(
            fetch.security.as_ref(),
            fetch.policy.as_ref(),
            &request.url,
            &request.url,
            fetch.context,
            CSPRedirectStatus::NoRedirect,
            prepared.block_all_mixed_content,
        );
        if let Some(effect) = mixed.effect {
            fetch
                .mixed_content_effects
                .lock()
                .expect("mixed content effect queue poisoned")
                .push(effect);
        }
        if let Some(reason) = mixed.blocked {
            return Err(RawResource::FailedWithRequest(
                request,
                format!("RawResource mixed-content admission: {reason:?}"),
            ));
        }
        let verdict = fetch.policy.AllowRequest(&CSPRequest {
            url: &request.url,
            url_before_redirects: &request.url,
            context: fetch.context,
            world: fetch.world,
            redirect: CSPRedirectStatus::NoRedirect,
            reporting: CSPReportingDisposition::Report,
            check_header_type: CSPCheckHeaderType::All,
        });
        fetch
            .policy_violations
            .lock()
            .expect("CSP effect queue poisoned")
            .extend(verdict.violations);
        if !verdict.allowed {
            return Err(RawResource::FailedWithRequest(
                request,
                "RawResource blocked by Content Security Policy",
            ));
        }
        request
            .fetch
            .as_mut()
            .expect("admitted FetchParameters")
            .upgrade_if_insecure = request.upgrade_if_insecure;
        Ok(self.NormalizeRequest(request))
    }
}
