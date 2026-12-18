//! The network service's cookie store: net/cookies (ParsedCookie,
//! CanonicalCookie, cookie_util, CookieMonster) and services/network's
//! RestrictedCookieManager, the per-frame door `document.cookie` reaches it
//! through (core/loader/cookie_jar.cc). One `CookieMonster` serves the
//! profile (its network context): the HTTP transport attaches its `Cookie`
//! request headers and stores its `Set-Cookie` response headers
//! (net/url_request/url_request_http_job.cc), and the Document reads and
//! writes the same store through `RestrictedCookieManager`. A profile on
//! disk gives it a `PersistentCookieStore` (net/extras/sqlite's role) over
//! `<profile>/Network/Cookies`; an ephemeral profile keeps cookies in
//! memory only.
//!
//! Translated from Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15. Not
//! translated: persisting session cookies (SetPersistSessionCookies),
//! CHIPS partition keys (partitioned cookies are
//! stored unpartitioned), cookie access delegates and First-Party Sets, and
//! the public-suffix list (`cookie_util::GetDomainAndRegistry` is a
//! documented approximation of registry_controlled_domains).

// Chromium identifiers keep their source spelling.
#![allow(non_snake_case, non_upper_case_globals)]

mod canonical_cookie;
mod cookie_monster;
mod cookie_util;
mod parsed_cookie;
mod persistent_cookie_store;
mod restricted_cookie_manager;

pub use canonical_cookie::{
    CanonicalCookie, CookieSameSite, CookieSourceScheme, CookieSourceType,
};
pub use cookie_monster::{CookieMonster, CookieOptions, SameSiteCookieContext};
pub use cookie_util::{ComputeSameSiteContext, Now};
pub(crate) use cookie_util::ParseCookieExpirationTime;
pub use parsed_cookie::ParsedCookie;
pub use persistent_cookie_store::PersistentCookieStore;
pub use restricted_cookie_manager::RestrictedCookieManager;
