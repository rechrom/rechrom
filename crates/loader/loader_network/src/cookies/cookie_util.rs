//! net/cookies/cookie_util.cc: cookie domain and path canonicalization,
//! expiration parsing, domain/path matching, prefixes and the same-site
//! context computation. Times are microseconds since the Unix epoch
//! (base::Time's resolution).

use super::cookie_monster::SameSiteCookieContext;
use url::Url;

/// base::Time::Now in microseconds since the Unix epoch.
pub fn Now() -> i64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(elapsed) => i64::try_from(elapsed.as_micros()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_micros()).unwrap_or(i64::MAX),
    }
}

pub(crate) const kMicrosecondsPerSecond: i64 = 1_000_000;

/// cookie_util.cc:358-360.
pub(crate) fn DomainIsHostOnly(domain_string: &str) -> bool {
    domain_string.is_empty() || !domain_string.starts_with('.')
}

/// cookie_util.cc:362-366.
pub(crate) fn CookieDomainAsHost(cookie_domain: &str) -> &str {
    if DomainIsHostOnly(cookie_domain) {
        cookie_domain
    } else {
        &cookie_domain[1..]
    }
}

fn HostIsIPAddress(host: &str) -> bool {
    host.starts_with('[') || host.parse::<std::net::Ipv4Addr>().is_ok()
}

/// net/base/registry_controlled_domains `GetDomainAndRegistry(host,
/// INCLUDE_PRIVATE_REGISTRIES)`.
///
/// Rechrom has no public-suffix list. This keeps the function's contract (an
/// IP address, a single label or a public suffix itself yields "") with an
/// approximation of the list: the registry is the last label, or the last
/// two labels for a two-letter country TLD under one of the generic
/// second-level labels (co.uk, com.au, ac.jp, ...). Private registries
/// (github.io, ...) are not known.
pub(crate) fn GetDomainAndRegistry(host: &str) -> String {
    const kGenericSecondLevel: &[&str] = &[
        "ac", "co", "com", "edu", "gob", "go", "gov", "gv", "ltd", "ne", "net", "or", "org",
        "plc", "sch",
    ];
    let host = host.trim_start_matches('.').trim_end_matches('.');
    if host.is_empty() || HostIsIPAddress(host) {
        return String::new();
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.iter().any(|label| label.is_empty()) {
        return String::new();
    }
    let tld = labels[labels.len() - 1];
    let registry_labels = if labels.len() >= 2
        && tld.len() == 2
        && kGenericSecondLevel.contains(&labels[labels.len() - 2])
    {
        2
    } else {
        1
    };
    if labels.len() <= registry_labels {
        return String::new();
    }
    labels[labels.len() - registry_labels - 1..].join(".")
}

/// cookie_util.cc:368-377.
pub(crate) fn GetEffectiveDomain(scheme: &str, host: &str) -> String {
    if matches!(scheme, "http" | "https" | "ws" | "wss") {
        return GetDomainAndRegistry(host);
    }
    CookieDomainAsHost(host).to_owned()
}

/// url::CanonicalizeHost for a cookie Domain attribute (lowercase ASCII,
/// IDNA to punycode). A leading dot is kept.
fn CanonicalizeHost(domain: &str) -> String {
    let (dot, rest) = match domain.strip_prefix('.') {
        Some(rest) => (".", rest),
        None => ("", domain),
    };
    match url::Host::parse(rest) {
        Ok(host) => format!("{dot}{host}"),
        Err(_) => String::new(),
    }
}

/// The host as GURL::host() spells it (IPv6 in brackets).
pub(crate) fn UrlHost(url: &Url) -> String {
    match url.host() {
        Some(url::Host::Ipv6(address)) => format!("[{address}]"),
        Some(host) => host.to_string(),
        None => String::new(),
    }
}

/// cookie_util.cc:379-509.
pub(crate) fn GetCookieDomainWithString(url: &Url, domain_string: &str) -> Option<String> {
    let url_host = UrlHost(url);
    // Disallow invalid hostnames containing multiple `.` at the end.
    if url_host.ends_with("..") {
        return None;
    }
    let is_host_ip = HostIsIPAddress(&url_host);
    let domain_matches_host = url_host.eq_ignore_ascii_case(domain_string)
        || domain_string
            .strip_prefix('.')
            .is_some_and(|rest| url_host.eq_ignore_ascii_case(rest));
    // If no domain was specified in the domain string, default to a host
    // cookie. A domain=IPADDR matching the url's address is a host cookie.
    if domain_string.is_empty() || (is_host_ip && domain_matches_host) {
        return Some(url_host);
    } else if is_host_ip {
        // IP address that don't have an empty or matching domain attribute
        // are invalid.
        return None;
    }
    // Disallow domain names with %-escaped characters.
    if domain_string.contains('%') {
        return None;
    }
    let mut cookie_domain = CanonicalizeHost(domain_string);
    if cookie_domain.is_empty() {
        return None;
    }
    if !cookie_domain.starts_with('.') {
        cookie_domain.insert(0, '.');
    }
    // Ensure |url| and |cookie_domain| have the same domain+registry.
    let url_domain_and_registry = GetEffectiveDomain(url.scheme(), &url_host);
    if url_domain_and_registry.is_empty() {
        // An exact match between the normalized domain attribute and the
        // request host is a host cookie.
        let normalized = domain_string
            .strip_prefix('.')
            .unwrap_or(domain_string)
            .to_ascii_lowercase();
        if url_host == normalized {
            return Some(normalized);
        }
        // Otherwise, IP addresses/intranet hosts/public suffixes can't set
        // domain cookies.
        return None;
    }
    if url_domain_and_registry != GetEffectiveDomain(url.scheme(), &cookie_domain) {
        // Can't set a cookie on a different domain + registry.
        return None;
    }
    // Ensure |url_host| is |cookie_domain| or one of its subdomains.
    let is_suffix = if url_host.len() < cookie_domain.len() {
        cookie_domain[1..] != url_host
    } else {
        !url_host.ends_with(cookie_domain.as_str())
    };
    if is_suffix {
        return None;
    }
    Some(cookie_domain)
}

/// base::Time::FromUTCExploded (days from the civil date), in microseconds.
fn FromUTCExploded(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> Option<i64> {
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=59).contains(&second)
    {
        return None;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if day > days_in_month[(month - 1) as usize] {
        return None;
    }
    // Howard Hinnant's days_from_civil.
    let y = if month <= 2 { year - 1 } else { year };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(((days * 24 + hour) * 60 + minute) * 60 * kMicrosecondsPerSecond + second * kMicrosecondsPerSecond)
}

/// cookie_util.cc:72-103 SaturatedTimeFromUTCExploded (Windows limits:
/// years 1601 - 30827).
fn SaturatedTimeFromUTCExploded(
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
) -> Option<i64> {
    if year > 30827 {
        return FromUTCExploded(2000, month, day.min(28), hour, minute, second).map(|_| i64::MAX);
    }
    if year < 1601 {
        // MinNonNullTime.
        return FromUTCExploded(2000, month, day.min(28), hour, minute, second)
            .map(|_| i64::MIN + 1);
    }
    FromUTCExploded(year, month, day, hour, minute, second)
}

/// cookie_util.cc:519-646 ParseCookieExpirationTime. None is base::Time()'s
/// null (an invalid expiration).
pub(crate) fn ParseCookieExpirationTime(time_string: &str) -> Option<i64> {
    const kMonths: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    const kDelimiters: &[u8] = b"\t !\"#$%&'()*+,-./;<=>?@[\\]^_`{|}~";
    let (mut month, mut day_of_month, mut year) = (0i64, 0i64, 0i64);
    let (mut hour, mut minute, mut second) = (0i64, 0i64, 0i64);
    let (mut found_day_of_month, mut found_month, mut found_time, mut found_year) =
        (false, false, false, false);
    for token in time_string
        .split(|c: char| c.is_ascii() && kDelimiters.contains(&(c as u8)))
        .filter(|token| !token.is_empty())
    {
        let numerical = token.as_bytes()[0].is_ascii_digit();
        if !numerical {
            // String field.
            if !found_month {
                if let Some(index) = kMonths.iter().position(|name| {
                    token.len() >= 3 && token.as_bytes()[..3].eq_ignore_ascii_case(name.as_bytes())
                }) {
                    month = index as i64 + 1;
                    found_month = true;
                }
            }
        } else if token.contains(':') {
            // Numeric field w/ a colon.
            let parts: Vec<&str> = token.split(':').collect();
            let unsigned = |part: &str| {
                (!part.is_empty() && part.bytes().all(|c| c.is_ascii_digit()))
                    .then(|| part.parse::<u32>().ok())
                    .flatten()
            };
            if !found_time && parts.len() == 3 {
                if let (Some(h), Some(m), Some(s)) =
                    (unsigned(parts[0]), unsigned(parts[1]), unsigned(parts[2]))
                {
                    hour = h as i64;
                    minute = m as i64;
                    second = s as i64;
                    found_time = true;
                }
            }
        } else if !found_day_of_month && token.len() <= 2 {
            // Numeric field: base::StringToInt is a perfect conversion.
            if let Ok(value) = token.parse::<i64>() {
                day_of_month = value;
                found_day_of_month = true;
            }
        } else if !found_year && token.len() <= 5 {
            if let Ok(value) = token.parse::<i64>() {
                year = value;
                found_year = true;
            }
        }
    }
    if !found_day_of_month || !found_month || !found_time || !found_year {
        return None;
    }
    // Normalize the year to expand abbreviated years to the full year.
    if (70..=99).contains(&year) {
        year += 1900;
    }
    if (0..=69).contains(&year) {
        year += 2000;
    }
    SaturatedTimeFromUTCExploded(year, month, day_of_month, hour, minute, second)
}

/// cookie_util.cc:648-671.
pub(crate) fn CanonPathWithString(url: &Url, path_string: &str) -> String {
    // The path was supplied in the cookie, we'll take it.
    if path_string.starts_with('/') {
        return path_string.to_owned();
    }
    // Defaults to the path of the request URL up to, but not including, the
    // right-most /.
    let url_path = url.path();
    match url_path.rfind('/') {
        None | Some(0) => "/".to_owned(),
        Some(index) => url_path[..index].to_owned(),
    }
}

/// cookie_util.cc:716-747.
pub(crate) fn IsDomainMatch(domain: &str, host: &str) -> bool {
    if host == domain {
        return true;
    }
    // Domain cookie must have an initial ".".
    if !domain.starts_with('.') {
        return false;
    }
    // The host with a "." prefixed.
    if &domain[1..] == host {
        return true;
    }
    // A pure suffix of the host.
    host.len() > domain.len() && host.ends_with(domain)
}

/// cookie_util.cc:749-784.
pub(crate) fn IsOnPath(cookie_path: &str, url_path: &str) -> bool {
    if cookie_path.is_empty() {
        return false;
    }
    if !url_path.starts_with(cookie_path) {
        return false;
    }
    !(cookie_path.len() != url_path.len()
        && !cookie_path.ends_with('/')
        && url_path.as_bytes()[cookie_path.len()] != b'/')
}

/// net/base/url_util.cc IsSubdomainOf.
pub(crate) fn IsSubdomainOf(subdomain: &str, superdomain: &str) -> bool {
    if subdomain == superdomain {
        return true;
    }
    if subdomain.len() <= superdomain.len() {
        return false;
    }
    subdomain.ends_with(superdomain)
        && subdomain.as_bytes()[subdomain.len() - superdomain.len() - 1] == b'.'
}

/// net/base/url_util.cc IsLocalhost.
pub(crate) fn IsLocalhost(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(host)) => {
            let host = host.trim_end_matches('.');
            host.eq_ignore_ascii_case("localhost")
                || host.to_ascii_lowercase().ends_with(".localhost")
        }
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

/// cookie_constants.h CookieAccessScheme.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CookieAccessScheme {
    NonCryptographic,
    Trustworthy,
    Cryptographic,
}

/// cookie_util.cc:709-714.
pub(crate) fn ProvisionalAccessScheme(url: &Url) -> CookieAccessScheme {
    if matches!(url.scheme(), "https" | "wss") {
        CookieAccessScheme::Cryptographic
    } else if IsLocalhost(url) {
        CookieAccessScheme::Trustworthy
    } else {
        CookieAccessScheme::NonCryptographic
    }
}

/// cookie_util.cc kPrefixes and CookiePrefix.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CookiePrefix {
    None,
    Secure,
    Host,
    Http,
    HostHttp,
}
const kPrefixes: [(&str, CookiePrefix); 4] = [
    ("__Secure-", CookiePrefix::Secure),
    ("__Host-Http-", CookiePrefix::HostHttp),
    ("__Http-", CookiePrefix::Http),
    ("__Host-", CookiePrefix::Host),
];

fn StartsWithIgnoringASCIICase(text: &str, prefix: &str) -> bool {
    text.len() >= prefix.len() && text.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// cookie_util.cc:786-794.
pub(crate) fn GetCookiePrefix(name: &str) -> CookiePrefix {
    kPrefixes
        .iter()
        .find(|(prefix, _)| StartsWithIgnoringASCIICase(name, prefix))
        .map_or(CookiePrefix::None, |(_, kind)| *kind)
}

/// cookie_util.cc:796-808.
pub(crate) fn HasHiddenPrefixName(cookie_value: &str) -> bool {
    let value = cookie_value.trim_start_matches([' ', '\t']);
    kPrefixes
        .iter()
        .any(|(prefix, _)| StartsWithIgnoringASCIICase(value, prefix))
}

/// cookie_util.cc:105-145, 818-838 with a URL.
pub(crate) fn IsCookiePrefixValid(
    prefix: CookiePrefix,
    url: &Url,
    secure: bool,
    http_only: bool,
    domain: &str,
    path: &str,
) -> bool {
    let secure_valid =
        secure && ProvisionalAccessScheme(url) != CookieAccessScheme::NonCryptographic;
    let host_valid = || {
        secure_valid
            && path == "/"
            && (domain.is_empty()
                || (HostIsIPAddress(&UrlHost(url)) && UrlHost(url) == domain))
    };
    match prefix {
        CookiePrefix::None => true,
        CookiePrefix::Secure => secure_valid,
        CookiePrefix::Host => host_valid(),
        CookiePrefix::Http => secure_valid && http_only,
        CookiePrefix::HostHttp => secure_valid && http_only && host_valid(),
    }
}

/// net::SchemefulSite of `url`: its scheme (ws/wss as http/https) and its
/// registrable domain, or its host when it has none.
fn SchemefulSite(scheme: &str, host: &str) -> (String, String) {
    let scheme = match scheme {
        "ws" => "http",
        "wss" => "https",
        other => other,
    };
    let site = GetDomainAndRegistry(host);
    let site = if site.is_empty() { host.to_ascii_lowercase() } else { site };
    (scheme.to_owned(), site)
}

/// The same-site context of a cookie access on `url` for a document or
/// request whose SiteForCookies is the site of `site_for_cookies` (an
/// origin's scheme and host): net::SiteForCookies::IsFirstPartyWithSchemefulMode
/// with schemeful same-site, then cookie_util.cc ComputeSameSiteContext's
/// same-site branch (SAME_SITE_STRICT when the initiator is the same site,
/// which is the case for the document's own accesses and its subresources).
/// `None` is a null SiteForCookies: cross-site.
pub fn ComputeSameSiteContext(url: &str, site_for_cookies: Option<(&str, &str)>) -> SameSiteCookieContext {
    let (Ok(url), Some((scheme, host))) = (Url::parse(url), site_for_cookies) else {
        return SameSiteCookieContext::CrossSite;
    };
    if SchemefulSite(url.scheme(), &UrlHost(&url)) == SchemefulSite(scheme, host) {
        SameSiteCookieContext::SameSiteStrict
    } else {
        SameSiteCookieContext::CrossSite
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiration_time_parses_rfc_dates() {
        assert_eq!(
            ParseCookieExpirationTime("Thu, 01 Jan 1970 00:00:01 GMT"),
            Some(kMicrosecondsPerSecond)
        );
        assert_eq!(
            ParseCookieExpirationTime("Sat, 15-Apr-17 21:01:22 GMT"),
            FromUTCExploded(2017, 4, 15, 21, 1, 22)
        );
        assert_eq!(ParseCookieExpirationTime("garbage"), None);
    }

    #[test]
    fn domain_attribute_must_cover_the_host() {
        let url = Url::parse("https://www.example.com/a/b").unwrap();
        assert_eq!(GetCookieDomainWithString(&url, ""), Some("www.example.com".into()));
        assert_eq!(GetCookieDomainWithString(&url, "example.com"), Some(".example.com".into()));
        assert_eq!(GetCookieDomainWithString(&url, "com"), None);
        assert_eq!(GetCookieDomainWithString(&url, "other.com"), None);
        assert_eq!(CanonPathWithString(&url, ""), "/a");
        assert!(IsOnPath("/a", "/a/b"));
        assert!(!IsOnPath("/a", "/ab"));
        assert!(IsDomainMatch(".example.com", "www.example.com"));
    }
}
