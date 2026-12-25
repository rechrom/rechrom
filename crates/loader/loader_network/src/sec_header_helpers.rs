// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: services/network/sec_header_helpers.cc:44-109,156-193,277-302;
// net/base/url_util.cc GetOriginRelation.
//! Fetch Metadata request headers (Sec-Fetch-Site / -Mode / -User / -Dest),
//! which the network service adds to every request to a potentially
//! trustworthy URL. Servers use them for resource isolation; bot filters
//! treat a Chrome User-Agent without them as an automated client.
//!
//! The initiator Chromium reads from `URLRequest::initiator()` is known here
//! for document navigations (NavigationRequestMetadata::requestor_origin;
//! none for a browser-initiated navigation, including the embedder's own
//! document load without metadata or referrer) and for requests with fetch
//! options (NetworkFetchOptions::requestor_origin). Subframe navigations
//! report Sec-Fetch-Dest "document" (URLRequest has no iframe destination
//! yet). Other subresource
//! requests do not carry their initiator through URLRequest yet, so they get
//! no fetch metadata rather than a wrong `Sec-Fetch-Site: none`. Script
//! requests recompute their relation over the redirect chain. Other
//! requests keep the headers computed for the first URL.
#![allow(non_snake_case)]

use crate::http_transport::{FetchMode, FetchOrigin};
use crate::{RequestDestination, URLRequest};
use weborigin::security::{OriginKey, SchemefulSite};

/// net::OriginRelation, ordered as Chromium's max() over the URL chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum OriginRelation {
    kSameOrigin,
    kSameSite,
    kCrossSite,
}

fn URLOrigin(url: &url::Url) -> Option<OriginKey> {
    Some(OriginKey::Tuple {
        scheme: url.scheme().to_owned(),
        host: url.host_str()?.to_owned(),
        port: url.port_or_known_default()?,
    })
}

// net/base/url_util.cc GetOriginRelation: same origin, else same schemeful
// site, else cross-site.
fn GetOriginRelation(target: &url::Url, origin: &OriginKey) -> OriginRelation {
    let Some(target) = URLOrigin(target) else {
        return OriginRelation::kCrossSite;
    };
    if &target == origin {
        OriginRelation::kSameOrigin
    } else if SchemefulSite::FromOrigin(&target) == SchemefulSite::FromOrigin(origin) {
        OriginRelation::kSameSite
    } else {
        OriginRelation::kCrossSite
    }
}

// sec_header_helpers.cc:44-57.
fn OriginRelationString(relation: Option<OriginRelation>) -> &'static str {
    match relation {
        None => "none",
        Some(OriginRelation::kSameOrigin) => "same-origin",
        Some(OriginRelation::kSameSite) => "same-site",
        Some(OriginRelation::kCrossSite) => "cross-site",
    }
}

// services/network/public/cpp/is_potentially_trustworthy.cc
// IsUrlPotentiallyTrustworthy: secure schemes and loopback hosts.
pub(crate) fn IsUrlPotentiallyTrustworthy(url: &url::Url) -> bool {
    match url.scheme() {
        "https" | "wss" | "file" => return true,
        "http" | "ws" => {}
        _ => return false,
    }
    match url.host() {
        Some(url::Host::Domain(host)) => {
            let host = host.trim_end_matches('.');
            host == "localhost" || host.ends_with(".localhost")
        }
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

// services/network/public/cpp/request_mode.cc RequestModeToString.
fn RequestModeToString(mode: FetchMode) -> &'static str {
    match mode {
        FetchMode::SameOrigin => "same-origin",
        FetchMode::NoCors => "no-cors",
        FetchMode::Cors => "cors",
        FetchMode::Navigate => "navigate",
    }
}

// services/network/public/cpp/request_destination.cc
// RequestDestinationToString (kUseFiveCharEmptyString).
fn RequestDestinationToString(destination: RequestDestination) -> &'static str {
    match destination {
        RequestDestination::kDocument => "document",
        RequestDestination::kStyleSheet => "style",
        RequestDestination::kScript => "script",
        RequestDestination::kImage => "image",
        RequestDestination::kVideo => "video",
        RequestDestination::kTrack => "track",
        RequestDestination::kFont => "font",
        RequestDestination::kFetch => "empty",
        RequestDestination::kReport => "report",
    }
}

fn RequestorOriginKey(origin: &navigation_history::RequestorOrigin) -> OriginKey {
    match origin {
        navigation_history::RequestorOrigin::Tuple { scheme, host, port } => OriginKey::Tuple {
            scheme: scheme.clone(),
            host: host.clone(),
            port: *port,
        },
        navigation_history::RequestorOrigin::Opaque(nonce) => OriginKey::Opaque(*nonce),
    }
}

fn FetchOriginKey(origin: &FetchOrigin) -> OriginKey {
    match origin {
        FetchOrigin::Tuple { scheme, host, port } => OriginKey::Tuple {
            scheme: scheme.clone(),
            host: host.clone(),
            port: *port,
        },
        FetchOrigin::Opaque(nonce) => OriginKey::Opaque(*nonce),
    }
}

/// sec_header_helpers.cc:277-302 SetFetchMetadataHeaders for the request's
/// first URL: Sec-Fetch-Site from the initiator relation, Sec-Fetch-Mode,
/// Sec-Fetch-User for a navigation with user activation and Sec-Fetch-Dest.
/// Caller-supplied values win, as the overwrite=false Mode header does.
pub(crate) fn SetFetchMetadataHeaders(request: &URLRequest, headers: &mut Vec<(String, String)>) {
    let Ok(target) = url::Url::parse(&request.url) else {
        return;
    };
    if !IsUrlPotentiallyTrustworthy(&target) {
        return;
    }
    // (initiator, mode, has_user_activation)
    let (initiator, mode, has_user_activation) = if let Some(navigation) = &request.navigation {
        (
            navigation.requestor_origin.as_ref().map(RequestorOriginKey),
            FetchMode::Navigate,
            navigation.had_transient_user_activation,
        )
    } else if let Some(fetch) = &request.fetch {
        (
            Some(FetchOriginKey(&fetch.requestor_origin)),
            fetch.mode,
            false,
        )
    } else if request.destination == RequestDestination::kDocument && request.referrer.is_empty() {
        // The embedder's own load (Page::Open, NavigationController::LoadURL
        // in Chromium): a browser-initiated navigation has neither an
        // initiator origin nor a referrer. Renderer-initiated document loads
        // carry their NavigationRequestMetadata or a referrer.
        (None, FetchMode::Navigate, false)
    } else {
        return;
    };
    // GetInitiatorRelation (sec_header_helpers.cc:102-138): no initiator is a
    // browser-initiated request.
    let relation = initiator.map(|origin| GetOriginRelation(&target, &origin));
    let mut set = |name: &str, value: &str| {
        if !headers
            .iter()
            .any(|(existing, _)| existing.eq_ignore_ascii_case(name))
        {
            headers.push((name.to_owned(), value.to_owned()));
        }
    };
    WriteMetadata(
        relation,
        mode,
        RequestDestinationToString(request.destination),
        has_user_activation,
        &mut set,
    );
}

fn WriteMetadata(
    relation: Option<OriginRelation>,
    mode: FetchMode,
    destination: &'static str,
    has_user_activation: bool,
    mut set: impl FnMut(&'static str, &'static str),
) {
    set("Sec-Fetch-Site", OriginRelationString(relation));
    set("Sec-Fetch-Mode", RequestModeToString(mode));
    if has_user_activation {
        set("Sec-Fetch-User", "?1");
    }
    set("Sec-Fetch-Dest", destination);
}

/// sec_header_helpers.cc:102-138,277-302. The least same-site hop wins.
pub(crate) fn SetScriptMetadata(
    fetch: &crate::NetworkFetchOptions,
    target: &url::Url,
    redirects: &[crate::RedirectInfo],
    headers: &mut hyper::header::HeaderMap,
) {
    use weborigin::content_security_policy::CSPRequestContext;
    for name in ["sec-fetch-site", "sec-fetch-mode", "sec-fetch-dest"] {
        headers.remove(name);
    }
    if !IsUrlPotentiallyTrustworthy(target) {
        return;
    }
    let origin = FetchOriginKey(&fetch.requestor_origin);
    let relation = redirects
        .iter()
        .filter_map(|hop| url::Url::parse(&hop.url_before_redirect).ok())
        .fold(GetOriginRelation(target, &origin), |site, url| {
            site.max(GetOriginRelation(&url, &origin))
        });
    let destination = match fetch.context {
        CSPRequestContext::WorkerMainScript => "worker",
        CSPRequestContext::WorkerScript => "script",
        _ => "empty",
    };
    WriteMetadata(
        Some(relation),
        fetch.mode,
        destination,
        false,
        |name, value| {
            headers.insert(name, hyper::header::HeaderValue::from_static(value));
        },
    );
}
