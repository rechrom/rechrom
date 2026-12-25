//! FrameFetchContext and FetchClientSettingsObject. The network receives a
//! policy snapshot and shared reporting queues, never a DOM or a callback to it.
use dom::Document;
use loader_network::fetch_policy::{
    DeriveRawLocalNetworkClientSecurityState, RawFetchFrameSecurity, RawFetchFrameSettings,
    RawFetchSecurityContext, RawLocalNetworkAccessEffect, RawMixedContentEffect,
};
use loader_network::{
    FetchCredentialsMode, FetchKeepaliveMetrics, FetchMode, FetchOrigin, FetchRedirectMode,
    NetworkFetchOptions, ReferrerPolicy,
};
use std::sync::{atomic::AtomicBool, Arc, Mutex};
use weborigin::content_security_policy::{
    CSPRequestContext, CSPRequestPolicy, CSPViolation, CSPWorld,
};

#[derive(Clone, Debug)]
pub struct RawResourceFetchOptions {
    pub security: Arc<RawFetchSecurityContext>,
    pub context: CSPRequestContext,
    pub world: CSPWorld,
    pub requestor_origin: FetchOrigin,
    pub mode: FetchMode,
    pub credentials: FetchCredentialsMode,
    pub redirect: FetchRedirectMode,
}

/// Effects belong to the initiating document, including after a redirect.
#[derive(Clone, Default)]
pub struct FetchContext {
    pub violations: Arc<Mutex<Vec<CSPViolation>>>,
    pub mixed_content_effects: Arc<Mutex<Vec<RawMixedContentEffect>>>,
    pub local_network_access_effects: Arc<Mutex<Vec<RawLocalNetworkAccessEffect>>>,
    pub context_detached: Arc<AtomicBool>,
    pub metrics: Arc<FetchKeepaliveMetrics>,
}

impl FetchContext {
    pub fn NetworkOptions(
        &self,
        policy: Arc<dyn CSPRequestPolicy>,
        upgrade_if_insecure: bool,
        options: RawResourceFetchOptions,
        keepalive: bool,
    ) -> NetworkFetchOptions {
        NetworkFetchOptions {
            mode: options.mode,
            credentials: options.credentials,
            redirect: options.redirect,
            keepalive,
            upgrade_if_insecure,
            requestor_origin: options.requestor_origin,
            storage_key: None,
            preflight_cache_mode: Default::default(),
            world: options.world,
            context: options.context,
            policy,
            policy_violations: self.violations.clone(),
            metrics: self.metrics.clone(),
            context_detached: self.context_detached.clone(),
            succeeded: Arc::new(AtomicBool::new(false)),
            failed: Arc::new(AtomicBool::new(false)),
            access_check_failed: Arc::new(AtomicBool::new(false)),
            security: options.security,
            mixed_content_effects: self.mixed_content_effects.clone(),
            policy_effect_wake: None,
            local_network_access_effects: self.local_network_access_effects.clone(),
        }
    }
}

/// Snapshot taken at send time (Blink fetch_manager.cc:1129-1156).
#[derive(Clone)]
pub struct FetchClientSettings {
    pub origin: FetchOrigin,
    pub referrer_policy: ReferrerPolicy,
    pub security: Arc<RawFetchSecurityContext>,
    pub policy: Arc<dyn CSPRequestPolicy>,
    pub context: FetchContext,
    pub storage_key: Arc<weborigin::security::StorageKey>,
    registry: dom::persistent_document::SecurityOriginSchemeRegistry,
}

impl FetchClientSettings {
    pub fn FromDocument(
        document: &Document,
        context: FetchContext,
        referrer_policy: ReferrerPolicy,
    ) -> Self {
        Self {
            origin: DocumentRequestOrigin(document),
            storage_key: Arc::new(
                document
                    .SecurityContext()
                    .PublicURLManager()
                    .StorageKey()
                    .clone(),
            ),
            registry: document
                .SecurityContext()
                .Origin()
                .SchemeRegistryForRequests(),
            referrer_policy,
            security: FrameFetchSecurity(document),
            policy: document.ContentSecurityPolicy().Snapshot(),
            context,
        }
    }

    /// DedicatedWorkerGlobalScope::Initialize, cc:241-273. Start a fresh
    /// policy container even when the HTTP response has no CSP headers.
    pub fn ForWorkerResponse(&self, url: &str, headers: &[(String, String)]) -> Self {
        let values = |name: &str| {
            headers
                .iter()
                .filter(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.clone())
                .collect::<Vec<_>>()
        };
        let origin = dom::persistent_document::SecurityOrigin::CreateForNavigation(
            url,
            None,
            std::rc::Rc::new(self.registry.clone()),
        );
        let policy = dom::content_security_policy::DocumentContentSecurityPolicy::default();
        policy.AddResponsePolicies(
            url,
            &values("content-security-policy"),
            &values("content-security-policy-report-only"),
            &origin,
        );
        let mut security = (*self.security).clone();
        if let Some(frame) = &mut security.current_frame {
            frame.block_all_mixed_content = policy.BlocksAllMixedContent();
        }
        if security.current_frame_is_top {
            security.top_frame = security.current_frame.clone();
        }
        Self {
            policy: policy.WorkerSnapshot(),
            referrer_policy: ReferrerPolicy::FromHeader(&values("referrer-policy").join(","))
                .unwrap_or_default(),
            security: Arc::new(security),
            ..self.clone()
        }
    }

    pub fn CorsRequest(
        &self,
        context: CSPRequestContext,
        with_credentials: bool,
    ) -> NetworkFetchOptions {
        let credentials = if with_credentials {
            FetchCredentialsMode::Include
        } else {
            FetchCredentialsMode::SameOrigin
        };
        self.Request(
            context,
            FetchMode::Cors,
            credentials,
            FetchRedirectMode::Follow,
            false,
        )
    }

    pub fn Request(
        &self,
        context: CSPRequestContext,
        mode: FetchMode,
        credentials: FetchCredentialsMode,
        redirect: FetchRedirectMode,
        keepalive: bool,
    ) -> NetworkFetchOptions {
        let mut fetch = self.context.NetworkOptions(
            self.policy.clone(),
            false,
            RawResourceFetchOptions {
                security: self.security.clone(),
                context,
                world: CSPWorld::Main,
                requestor_origin: self.origin.clone(),
                mode,
                credentials,
                redirect,
            },
            keepalive,
        );
        fetch.storage_key = Some(self.storage_key.clone());
        fetch
    }
}

pub fn DocumentRequestOrigin(d: &Document) -> FetchOrigin {
    let origin = d.SecurityContext().Origin();
    if origin.SerializesAsNull() && !origin.IsOpaque() {
        return FetchOrigin::Opaque(origin.DeriveNewOpaqueOrigin().OpaqueNonce().unwrap());
    }
    match origin.Tuple() {
        Some(origin) => FetchOrigin::Tuple {
            scheme: origin.scheme.clone(),
            host: origin.host.clone(),
            port: origin.port,
        },
        None => FetchOrigin::Opaque(origin.OpaqueNonce().expect("opaque origin nonce")),
    }
}

/// The fetch security context of a request from `document`, as if its frame
/// were the top frame (BaseFetchContext / FrameFetchContext::
/// GetFetchClientSettingsObject). A child frame's request replaces the top
/// frame with its top Document's (`ForChildFrame`).
pub fn FrameFetchSecurity(document: &Document) -> Arc<RawFetchSecurityContext> {
    let security = document.SecurityContext();
    let client_security = DeriveRawLocalNetworkClientSecurityState(
        security.AddressSpace(),
        security.IsSecureContext(),
        false,
        false,
        false,
    );
    let frame = RawFetchFrameSecurity {
        origin: security.Origin().ProtectedOriginForRequest(),
        settings: RawFetchFrameSettings {
            strict_mixed_content_checking: false,
            strictly_block_blockable_mixed_content: false,
            allow_running_insecure_content: false,
        },
        block_all_mixed_content: document
            .ContentSecurityPolicy()
            .PrepareRequestURL(document.BaseURL().AsStr())
            .block_all_mixed_content,
    };
    Arc::new(RawFetchSecurityContext {
        current_frame: Some(frame.clone()),
        top_frame: Some(frame),
        current_frame_is_top: true,
        content_settings_client: None,
        mixed_content_autoupgrade: true,
        local_network_access_checks: false,
        target_address_space: security.AddressSpace(),
        local_network_access_client_security_state: Some(client_security),
        block_local_request: false,
        local_network_access_policy: None,
        keepalive_redirect_frame: None,
        address_space_overrides: None,
    })
}

/// A child frame's request security: its own frame facts under its top
/// frame's (MixedContentChecker reads both the requesting and the top frame).
pub fn FrameFetchSecurityForChildFrame(
    document: &Document,
    top: &Document,
) -> Arc<RawFetchSecurityContext> {
    let mut security = FrameFetchSecurity(document);
    let top_security = FrameFetchSecurity(top);
    let context = Arc::get_mut(&mut security).expect("new request security inputs");
    context.current_frame_is_top = false;
    context.top_frame = top_security.current_frame.clone();
    security
}
