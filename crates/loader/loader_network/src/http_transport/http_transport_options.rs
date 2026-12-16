// cpp: http_transport/http_transport_options.h:6-31
#[derive(Clone, Debug)]
pub struct HTTPTransportOptions {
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
    /// The network context's cookie store (URLRequestContext::cookie_store,
    /// one per profile's NetworkContext). Every transport and XHR transport
    /// built from clones of these options shares it; `None` is a context
    /// without a cookie store (URLRequestHttpJob sends and saves none).
    pub cookie_store: Option<std::sync::Arc<crate::cookies::CookieMonster>>,
}

/// version_info::GetVersionNumber (components/version_info): the product
/// version the reduced User-Agent string and the User-Agent Client Hints
/// metadata report (reduced: MAJOR.0.0.0).
pub const PRODUCT_VERSION: &str = "154.0.0.0";
/// version_info::GetMajorVersionNumber.
pub const PRODUCT_MAJOR_VERSION: &str = "154";

// cpp: components/embedder_support/user_agent_utils.cc:301-328
// GetUnifiedPlatform: the frozen OS token of the reduced User-Agent.
#[allow(non_snake_case)]
fn GetUnifiedPlatform() -> &'static str {
    if cfg!(target_os = "macos") {
        "Macintosh; Intel Mac OS X 10_15_7"
    } else if cfg!(target_os = "windows") {
        "Windows NT 10.0; Win64; x64"
    } else {
        "X11; Linux x86_64"
    }
}

impl Default for HTTPTransportOptions {
    fn default() -> Self {
        Self {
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
            // embedder_support::BuildUserAgentFromOSAndProduct(
            // GetUnifiedPlatform(), product) (user_agent_utils.cc:301-328,
            // 841): the reduced platform token of the OS Rechrom runs on.
            user_agent: format!(
                "Mozilla/5.0 ({}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{} Safari/537.36",
                GetUnifiedPlatform(),
                PRODUCT_VERSION
            ),
            accept_language: "en-US,en;q=0.9".to_owned(),
            user_agent_metadata: None,
            // A fresh in-memory store per set of options: the Page that
            // builds its loader and XHR transport from them owns it.
            cookie_store: Some(std::sync::Arc::new(crate::cookies::CookieMonster::new())),
        }
    }
}
