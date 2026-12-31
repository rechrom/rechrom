//! net/cookies/canonical_cookie.cc and cookie_base.cc: one stored cookie,
//! its creation from a cookie line and its access checks.

use super::cookie_monster::{CookieOptions, SameSiteCookieContext};
use super::cookie_util::{self, CookieAccessScheme, kMicrosecondsPerSecond};
use super::parsed_cookie::ParsedCookie;
use url::Url;

/// cookie_constants.h CookieSameSite.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CookieSameSite {
    Unspecified,
    NoRestriction,
    LaxMode,
    StrictMode,
}

/// cookie_constants.h CookieEffectiveSameSite (non-legacy access semantics;
/// CanonicalCookie::GetLaxAllowUnsafeThresholdAge is TimeDelta::Min(), so an
/// unspecified SameSite is always LAX_MODE).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CookieEffectiveSameSite {
    NoRestriction,
    LaxMode,
    StrictMode,
}

/// cookie_constants.h CookieSourceScheme.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CookieSourceScheme {
    NonSecure,
    Secure,
}

/// cookie_constants.h CookieSourceType.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CookieSourceType {
    HTTP,
    Script,
    Other,
}

/// The outcome of IsSetPermittedInContext: whether the set is included and
/// whether the source may touch Secure cookies (CookieAccessResult's
/// `status.IsInclude()` and `is_allowed_to_access_secure_cookies`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CookieAccessResult {
    pub(crate) include: bool,
    pub(crate) is_allowed_to_access_secure_cookies: bool,
}

#[derive(Clone, Debug)]
pub struct CanonicalCookie {
    name: String,
    value: String,
    domain: String,
    path: String,
    creation: i64,
    /// None is a session cookie (a null expiry).
    expiry: Option<i64>,
    last_access: i64,
    secure: bool,
    httponly: bool,
    same_site: CookieSameSite,
    source_scheme: CookieSourceScheme,
    source_port: u16,
    source_type: CookieSourceType,
}

impl CanonicalCookie {
    pub fn Name(&self) -> &str {
        &self.name
    }
    pub fn Value(&self) -> &str {
        &self.value
    }
    pub fn Domain(&self) -> &str {
        &self.domain
    }
    pub fn Path(&self) -> &str {
        &self.path
    }
    pub fn CreationDate(&self) -> i64 {
        self.creation
    }
    pub(crate) fn SetCreationDate(&mut self, creation: i64) {
        self.creation = creation;
    }
    pub fn ExpiryDate(&self) -> Option<i64> {
        self.expiry
    }
    pub fn LastAccessDate(&self) -> i64 {
        self.last_access
    }
    pub(crate) fn SetLastAccessDate(&mut self, time: i64) {
        self.last_access = time;
    }
    pub fn SecureAttribute(&self) -> bool {
        self.secure
    }
    pub fn IsHttpOnly(&self) -> bool {
        self.httponly
    }
    pub fn SameSite(&self) -> CookieSameSite {
        self.same_site
    }
    pub fn SourceScheme(&self) -> CookieSourceScheme {
        self.source_scheme
    }
    pub fn SourcePort(&self) -> u16 {
        self.source_port
    }
    pub fn SourceType(&self) -> CookieSourceType {
        self.source_type
    }
    /// canonical_cookie.h IsPersistent.
    pub fn IsPersistent(&self) -> bool {
        self.expiry.is_some()
    }
    /// canonical_cookie.h IsExpired.
    pub fn IsExpired(&self, current: i64) -> bool {
        self.expiry.is_some_and(|expiry| current >= expiry)
    }
    /// cookie_base.h IsDomainCookie.
    pub fn IsDomainCookie(&self) -> bool {
        !cookie_util::DomainIsHostOnly(&self.domain)
    }
    /// cookie_base.cc:457-459.
    pub(crate) fn DomainWithoutDot(&self) -> &str {
        cookie_util::CookieDomainAsHost(&self.domain)
    }
    /// cookie_base.cc:433-439.
    pub fn IsOnPath(&self, url_path: &str) -> bool {
        cookie_util::IsOnPath(&self.path, url_path)
    }
    pub fn IsDomainMatch(&self, host: &str) -> bool {
        cookie_util::IsDomainMatch(&self.domain, host)
    }
    /// cookie_base.cc:486-505 RefUniqueKey with scheme- and port-bound
    /// cookies disabled, unpartitioned: (name, domain, path).
    pub(crate) fn IsEquivalent(&self, other: &Self) -> bool {
        self.name == other.name && self.domain == other.domain && self.path == other.path
    }
    /// canonical_cookie.h StrictlyUniqueKey, unpartitioned and with scheme-
    /// and port-bound cookies disabled: (name, domain, path), the row a
    /// persistent store keeps the cookie in.
    pub(crate) fn StrictlyUniqueKey(&self) -> (String, String, String) {
        (self.name.clone(), self.domain.clone(), self.path.clone())
    }

    /// canonical_cookie.cc:745-790 FromStorage: a cookie read back from a
    /// persistent store, unpartitioned, without priority or last-update
    /// date. Returns None unless the stored fields form a canonical cookie
    /// (IsCanonicalForFromStorage: a name or value, a domain and a path
    /// starting with '/').
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn FromStorage(
        name: String,
        value: String,
        domain: String,
        path: String,
        creation: i64,
        expiry: Option<i64>,
        last_access: i64,
        secure: bool,
        httponly: bool,
        same_site: CookieSameSite,
        source_scheme: CookieSourceScheme,
        source_port: u16,
        source_type: CookieSourceType,
    ) -> Option<Self> {
        if (name.is_empty() && value.is_empty()) || domain.is_empty() || !path.starts_with('/') {
            return None;
        }
        Some(Self {
            name,
            value,
            domain,
            path,
            creation,
            expiry,
            last_access,
            secure,
            httponly,
            same_site,
            source_scheme,
            source_port,
            source_type,
        })
    }

    /// canonical_cookie.cc:218-262.
    fn ParseExpiration(parsed: &ParsedCookie, current: i64, server_time: i64) -> Option<i64> {
        // First, try the Max-Age attribute.
        if let Some(max_age) = parsed.MaxAge() {
            // base::StringToInt64: a "perfect" conversion (no whitespace,
            // sign allowed).
            let perfect = !max_age.is_empty()
                && max_age
                    .strip_prefix(['-', '+'])
                    .unwrap_or(max_age)
                    .bytes()
                    .all(|c| c.is_ascii_digit())
                && !max_age.strip_prefix(['-', '+']).unwrap_or(max_age).is_empty();
            if perfect {
                match max_age.parse::<i64>() {
                    Ok(max_age) => {
                        // "If delta-seconds is less than or equal to zero
                        // (0), let expiry-time be the earliest representable
                        // date and time."
                        if max_age <= 0 {
                            return Some(i64::MIN);
                        }
                        return Some(
                            current.saturating_add(max_age.saturating_mul(kMicrosecondsPerSecond)),
                        );
                    }
                    // A best-effort conversion that overflowed saturates.
                    Err(_) => {
                        return Some(if max_age.starts_with('-') { i64::MIN } else { i64::MAX });
                    }
                }
            }
        }
        let expires = parsed.Expires().filter(|expires| !expires.is_empty())?;
        // Adjust for clock skew between server and host.
        let parsed_expiry = cookie_util::ParseCookieExpirationTime(expires)?;
        Some(parsed_expiry.saturating_add(current.saturating_sub(server_time)))
    }

    /// canonical_cookie.cc:265-294: at most 400 days after creation
    /// (time-limited insecure cookies are disabled).
    fn ValidateAndAdjustExpiryDate(expiry: Option<i64>, creation: i64) -> Option<i64> {
        let expiry = expiry?;
        let maximum = creation.saturating_add(400 * 24 * 60 * 60 * kMicrosecondsPerSecond);
        Some(expiry.min(maximum))
    }

    /// canonical_cookie.cc:297-536 CanonicalCookie::Create (unpartitioned).
    pub fn Create(
        url: &Url,
        cookie_line: &str,
        creation_time: i64,
        server_time: Option<i64>,
        source_type: CookieSourceType,
    ) -> Option<Self> {
        let parsed = ParsedCookie::new(cookie_line);
        if !parsed.IsValid() {
            return None;
        }
        let domain = cookie_util::GetCookieDomainWithString(url, parsed.Domain().unwrap_or(""));
        let path = cookie_util::CanonPathWithString(url, parsed.Path().unwrap_or(""));
        let server_time = server_time.unwrap_or(creation_time);
        let prefix = cookie_util::GetCookiePrefix(parsed.Name());
        let mut is_cookie_prefix_valid = cookie_util::IsCookiePrefixValid(
            prefix,
            url,
            parsed.IsSecure(),
            parsed.IsHttpOnly(),
            parsed.Domain().unwrap_or(""),
            parsed.Path().unwrap_or(""),
        );
        if parsed.Name().is_empty() {
            is_cookie_prefix_valid = !cookie_util::HasHiddenPrefixName(parsed.Value());
        }
        // Each failed check is an exclusion reason; any one rejects.
        let domain = domain?;
        if !is_cookie_prefix_valid {
            return None;
        }
        // Cookies set from a secure scheme, or with Secure, act as set by a
        // secure origin (canonical_cookie.cc:446-462).
        let source_scheme = if parsed.IsSecure() || matches!(url.scheme(), "https" | "wss") {
            CookieSourceScheme::Secure
        } else {
            CookieSourceScheme::NonSecure
        };
        let expiry = Self::ParseExpiration(&parsed, creation_time, server_time);
        let expiry = Self::ValidateAndAdjustExpiryDate(expiry, creation_time);
        Some(Self {
            name: parsed.Name().to_owned(),
            value: parsed.Value().to_owned(),
            domain,
            path,
            creation: creation_time,
            expiry,
            last_access: creation_time,
            secure: parsed.IsSecure(),
            httponly: parsed.IsHttpOnly(),
            same_site: parsed.SameSite(),
            source_scheme,
            source_port: url.port_or_known_default().unwrap_or(0),
            source_type,
        })
    }

    /// canonical_cookie.cc:845-870.
    pub(crate) fn IsEquivalentForSecureCookieMatching(&self, secure_cookie: &Self) -> bool {
        let same_name = self.name == secure_cookie.name;
        let domain_match =
            cookie_util::IsSubdomainOf(self.DomainWithoutDot(), secure_cookie.DomainWithoutDot())
                || cookie_util::IsSubdomainOf(
                    secure_cookie.DomainWithoutDot(),
                    self.DomainWithoutDot(),
                );
        let path_match = secure_cookie.IsOnPath(&self.path);
        same_name && domain_match && path_match
    }

    /// cookie_base.cc:549-571.
    fn GetEffectiveSameSite(&self) -> CookieEffectiveSameSite {
        match self.same_site {
            CookieSameSite::Unspecified | CookieSameSite::LaxMode => CookieEffectiveSameSite::LaxMode,
            CookieSameSite::NoRestriction => CookieEffectiveSameSite::NoRestriction,
            CookieSameSite::StrictMode => CookieEffectiveSameSite::StrictMode,
        }
    }

    /// cookie_base.cc:103-297 IncludeForRequestURL: whether the cookie is
    /// included in a request (or a script read) of `url`.
    pub fn IncludeForRequestURL(&self, url: &Url, options: &CookieOptions) -> bool {
        // Filter out HttpOnly cookies, per options.
        if options.exclude_httponly && self.httponly {
            return false;
        }
        // Secure cookies should not be included in requests for URLs with an
        // insecure scheme, unless it is a localhost url. Scheme and port
        // mismatches are warnings (scheme- and port-bound cookies are off).
        if cookie_util::ProvisionalAccessScheme(url) == CookieAccessScheme::NonCryptographic
            && self.secure
        {
            return false;
        }
        // Don't include cookies for requests that don't apply to the cookie
        // domain, or whose path does not path-match the cookie-path.
        if !self.IsDomainMatch(&cookie_util::UrlHost(url)) || !self.IsOnPath(url.path()) {
            return false;
        }
        // Don't include same-site cookies for cross-site requests.
        let context = options.same_site_cookie_context;
        match self.GetEffectiveSameSite() {
            CookieEffectiveSameSite::StrictMode
                if context < SameSiteCookieContext::SameSiteStrict =>
            {
                return false
            }
            CookieEffectiveSameSite::LaxMode if context < SameSiteCookieContext::SameSiteLax => {
                return false
            }
            _ => {}
        }
        // SameSite=None cookies without the Secure attribute are ignored.
        !(self.same_site == CookieSameSite::NoRestriction && !self.secure)
    }

    /// cookie_base.cc:299-431 IsSetPermittedInContext.
    pub(crate) fn IsSetPermittedInContext(
        &self,
        source_url: &Url,
        options: &CookieOptions,
        cookieable_schemes: &[&str],
    ) -> CookieAccessResult {
        let mut include = cookieable_schemes.contains(&source_url.scheme());
        if !self.IsDomainMatch(&cookie_util::UrlHost(source_url)) {
            include = false;
        }
        let is_allowed_to_access_secure_cookies =
            cookie_util::ProvisionalAccessScheme(source_url) != CookieAccessScheme::NonCryptographic;
        if !is_allowed_to_access_secure_cookies && self.secure {
            include = false;
        }
        if options.exclude_httponly && self.httponly {
            include = false;
        }
        // SameSite=None cookies without the Secure attribute are rejected.
        if self.same_site == CookieSameSite::NoRestriction && !self.secure {
            include = false;
        }
        // Strict and Lax cookies may be set from a context qualifying for
        // Lax cookies (cookie_base.cc:386-421).
        if self.GetEffectiveSameSite() != CookieEffectiveSameSite::NoRestriction
            && options.same_site_cookie_context < SameSiteCookieContext::SameSiteLax
        {
            include = false;
        }
        CookieAccessResult {
            include,
            is_allowed_to_access_secure_cookies,
        }
    }

    /// canonical_cookie.cc:126-136, 1114-1131 BuildCookieLine.
    pub fn BuildCookieLine<'a>(cookies: impl IntoIterator<Item = &'a CanonicalCookie>) -> String {
        let mut cookie_line = String::new();
        for cookie in cookies {
            if !cookie_line.is_empty() {
                cookie_line.push_str("; ");
            }
            // A nameless cookie ("AAA") is sent back as its value alone.
            if !cookie.name.is_empty() {
                cookie_line.push_str(&cookie.name);
                cookie_line.push('=');
            }
            cookie_line.push_str(&cookie.value);
        }
        cookie_line
    }
}
