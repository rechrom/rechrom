//! Fetch/CORS rules shared by Headers, XMLHttpRequest and the network service.
//! Chromium 6c1d401f services/network/public/cpp/cors/cors.cc:98-123,145-201,
//! 246-278,367-470 and services/network/cors/preflight_controller.cc:87-163.
mod preflight_cache;
use foundation::StableSort;
use crate::FetchCredentialsMode;
use http::header::HeaderMap;
pub(crate) use preflight_cache::PreflightResult;
pub use preflight_cache::PreflightCache;
pub use loader_network_base::PreflightCacheMode;

/// FetchUtils::IsForbiddenMethod (CONNECT, TRACE, TRACK).
pub fn IsForbiddenMethod(method: &str) -> bool {
    ["CONNECT", "TRACE", "TRACK"]
        .iter()
        .any(|forbidden| method.eq_ignore_ascii_case(forbidden))
}

/// FetchUtils::NormalizeMethod: the six methods are upper-cased.
pub fn NormalizeMethod(method: &str) -> String {
    for known in ["DELETE", "GET", "HEAD", "OPTIONS", "POST", "PUT"] {
        if method.eq_ignore_ascii_case(known) {
            return known.into();
        }
    }
    method.into()
}

/// cors::IsForbiddenRequestHeader (fetch spec "forbidden request-header").
pub fn IsForbiddenRequestHeader(name: &str, value: &str) -> bool {
    const FORBIDDEN: &[&str] = &[
        "accept-charset",
        "accept-encoding",
        "access-control-request-headers",
        "access-control-request-method",
        "connection",
        "content-length",
        "cookie",
        "cookie2",
        "date",
        "dnt",
        "expect",
        "host",
        "keep-alive",
        "origin",
        "referer",
        "set-cookie",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
        "via",
    ];
    let lower = name.to_ascii_lowercase();
    if FORBIDDEN.contains(&lower.as_str())
        || lower.starts_with("proxy-")
        || lower.starts_with("sec-")
    {
        return true;
    }
    matches!(
        lower.as_str(),
        "x-http-method" | "x-http-method-override" | "x-method-override"
    ) && value
        .split(',')
        .any(|method| IsForbiddenMethod(method.trim()))
}

/// FetchUtils::IsForbiddenResponseHeaderName.
pub fn IsForbiddenResponseHeaderName(name: &str) -> bool {
    name.eq_ignore_ascii_case("set-cookie") || name.eq_ignore_ascii_case("set-cookie2")
}

pub fn IsCorsSafelistedMethod(method: &str) -> bool {
    matches!(method, "GET" | "HEAD" | "POST")
}

pub fn IsSafelistedHeader(name: &str, value: &str) -> bool {
    if value.len() > 128 {
        return false;
    }
    let unsafe_byte =
        |b: u8| (b < 0x20 && b != b'\t') || b == 0x7f || b"\"():<>?@[\\]{}".contains(&b);
    match name.to_ascii_lowercase().as_str() {
        "accept" => !value.bytes().any(unsafe_byte),
        "accept-language" | "content-language" => value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" *,-.;=".contains(&b)),
        "content-type" => {
            !value.bytes().any(unsafe_byte)
                && matches!(
                    value
                        .split(';')
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .to_ascii_lowercase()
                        .as_str(),
                    "application/x-www-form-urlencoded" | "multipart/form-data" | "text/plain"
                )
        }
        "range" => value
            .strip_prefix("bytes=")
            .and_then(|v| v.split_once('-'))
            .is_some_and(|(start, end)| {
                let digits = |v: &str| v.bytes().all(|b| b.is_ascii_digit());
                !start.is_empty()
                    && digits(start)
                    && digits(end)
                    && start
                        .parse::<u64>()
                        .is_ok_and(|a| end.is_empty() || end.parse::<u64>().is_ok_and(|b| b >= a))
            }),
        _ => false,
    }
}

pub fn IsNoCorsSafelistedHeader(name: &str, value: &str) -> bool {
    !name.eq_ignore_ascii_case("range") && IsSafelistedHeader(name, value)
}

pub fn IsSafelistedResponseHeader(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "cache-control"
            | "content-language"
            | "content-length"
            | "content-type"
            | "expires"
            | "last-modified"
            | "pragma"
    )
}

/// Only author headers still present on this hop count. The UA's Origin,
/// Referer, cookies and Fetch Metadata never trigger a preflight.
pub(crate) fn UnsafeNames(author: &[(String, String)], current: &HeaderMap) -> Vec<String> {
    let mut names = Vec::new();
    let mut safe = Vec::new();
    let mut size = 0;
    for (name, value) in author {
        if !current.contains_key(name) || IsForbiddenRequestHeader(name, value) {
            continue;
        }
        if IsSafelistedHeader(name, value) {
            size += value.len();
            safe.push(name.to_ascii_lowercase());
        } else {
            names.push(name.to_ascii_lowercase());
        }
    }
    if size > 1024 {
        names.extend(safe);
    }
    names.stable_sort();
    names.dedup();
    names
}

fn single<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let first = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(first)
}

pub(crate) fn CheckAccess(
    headers: &HeaderMap,
    origin: &str,
    credentials: FetchCredentialsMode,
) -> bool {
    let include = credentials == FetchCredentialsMode::Include;
    let allow = single(headers, "access-control-allow-origin");
    (allow == Some(origin) || (!include && allow == Some("*")))
        && (!include || single(headers, "access-control-allow-credentials") == Some("true"))
}
