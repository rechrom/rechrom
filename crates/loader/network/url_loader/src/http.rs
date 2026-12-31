//! One request value passed unchanged from script and URL clients to HTTP.
// cpp: http_transport/http_request.h:12-18
#[derive(Clone, Debug, Default)]
pub struct HTTPRequestData {
    pub method: String,
    pub url: String,
    pub referrer: String,
    /// None preserves an existing caller-prepared referrer. Document resource
    /// owners always supply Some(document policy), including explicit omission.
    pub referrer_policy: Option<crate::ReferrerPolicy>,
    pub body: Vec<u8>,
    pub headers: Vec<(String, String)>,
    pub priority: HTTPRequestPriority,
    pub fetch: Option<crate::NetworkFetchOptions>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum HTTPRequestPriority {
    #[default]
    Normal = 0,
    High = 1,
    /// Chromium's `ResourceLoadPriority::kVeryHigh`, mapped to the network
    /// service's HIGHEST priority for parser/render-blocking resources.
    VeryHigh = 2,
}
