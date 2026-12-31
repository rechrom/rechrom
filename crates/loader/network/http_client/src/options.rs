// cpp: http_transport/http_transport_options.h:6-31
#[derive(Clone, Debug)]
pub struct HTTPTransportOptions {
    pub backend: super::NetworkTransport,
    pub trace_requests: bool,
    pub connect_timeout_ms: i64,
    pub timeout_ms: i64,
    pub stall_timeout_ms: i64,
    pub max_response_bytes: usize,
    pub max_parallel_requests: usize,
    pub max_retries: usize,
    pub user_agent: String,
    pub accept_language: String,
    /// The embedder's User-Agent Client Hints metadata
    /// (ContentBrowserClient::GetUserAgentMetadata, embedder_support::
    /// GetUserAgentMetadata), from which the low-entropy Sec-CH-UA,
    /// Sec-CH-UA-Mobile and Sec-CH-UA-Platform request headers are built.
    /// `None` sends none (client_hints.cc:683-709 `disable_due_to_custom_ua`:
    /// no metadata for the request's user agent).
    pub user_agent_metadata: Option<weborigin::user_agent_metadata::UserAgentMetadata>,
    /// Shared by the network context's Window and worker transports.
    pub preflight_cache: std::sync::Arc<cors::PreflightCache>,
    /// The network context's cookie store (URLRequestContext::cookie_store,
    /// one per profile's NetworkContext). Every transport and XHR transport
    /// built from clones of these options shares it; `None` is a context
    /// without a cookie store (URLRequestHttpJob sends and saves none).
    pub cookie_store: Option<std::sync::Arc<cookies::CookieMonster>>,
}

/// version_info::GetVersionNumber (components/version_info): the product
/// version the reduced User-Agent string and the User-Agent Client Hints
/// metadata report (reduced: MAJOR.0.0.0).
pub const PRODUCT_VERSION: &str = "154.0.0.0";
/// version_info::GetMajorVersionNumber.
pub const PRODUCT_MAJOR_VERSION: &str = "154";

impl Default for HTTPTransportOptions {
    fn default() -> Self {
        Self {
            backend: Default::default(),
            trace_requests: false,
            connect_timeout_ms: 30_000,
            timeout_ms: 0,
            // Chromium does not impose one generic response-header/body-idle
            // deadline on ordinary navigations. Once the connection is made,
            // keep waiting for network progress until the request is cancelled
            // or the transport reports a concrete error. Embedders can still
            // opt into a finite stall policy explicitly.
            stall_timeout_ms: 0,
            max_response_bytes: 64 * 1024 * 1024,
            max_parallel_requests: 8,
            max_retries: 1,
            // An embedding supplies the complete UA and matching client hints.
            // A standalone transport has no host OS or product branding facts.
            user_agent: format!("Rechrom/{PRODUCT_VERSION}"),
            accept_language: "en-US,en;q=0.9".to_owned(),
            user_agent_metadata: None,
            // A fresh in-memory store per set of options: the Page that
            // builds its loader and XHR transport from them owns it.
            preflight_cache: Default::default(),
            cookie_store: Some(std::sync::Arc::new(cookies::CookieMonster::new())),
        }
    }
}

impl HTTPTransportOptions {
    pub(crate) fn policy(&self) -> http_exchange::RequestPolicy<'_> {
        http_exchange::RequestPolicy {
            credentials: self.backend.credentials(),
            trace_requests: self.trace_requests,
            user_agent: &self.user_agent,
            accept_language: &self.accept_language,
            user_agent_metadata: self.user_agent_metadata.as_ref(),
            preflight_cache: &self.preflight_cache,
            cookie_store: self.cookie_store.as_deref(),
        }
    }
}
