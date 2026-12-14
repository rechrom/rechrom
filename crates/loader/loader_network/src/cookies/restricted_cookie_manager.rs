//! services/network/restricted_cookie_manager.cc: the script door to the
//! network context's cookie store that a frame's CookieJar
//! (core/loader/cookie_jar.cc) calls for `document.cookie`. HttpOnly cookies
//! are neither returned nor writable through it.

use super::canonical_cookie::{CanonicalCookie, CookieSourceType};
use super::cookie_monster::{CookieMonster, CookieOptions};
use super::cookie_util;
use std::sync::Arc;
use url::Url;

/// network::RestrictedCookieManager over one CookieMonster. Cloning shares
/// the store, as every frame's manager of a profile does.
#[derive(Clone, Debug)]
pub struct RestrictedCookieManager {
    cookie_store: Arc<CookieMonster>,
}

/// A script access's same-site context from the document's SiteForCookies
/// (cookie_util.cc ComputeSameSiteContextForScriptGet / ForScriptSet).
fn ScriptOptions(url: &str, site_for_cookies: Option<(&str, &str)>) -> CookieOptions {
    CookieOptions::ForScript(cookie_util::ComputeSameSiteContext(url, site_for_cookies))
}

/// The cookie URL without its fragment (Document::CookieURL is the
/// document's URL).
fn CookieURL(url: &str) -> Option<Url> {
    let mut url = Url::parse(url).ok()?;
    url.set_fragment(None);
    Some(url)
}

impl RestrictedCookieManager {
    pub fn new(cookie_store: Arc<CookieMonster>) -> Self {
        Self { cookie_store }
    }

    pub fn CookieStore(&self) -> &Arc<CookieMonster> {
        &self.cookie_store
    }

    /// RestrictedCookieManager::GetCookiesString
    /// (restricted_cookie_manager.cc GetAllForUrl + BuildCookieLine): the
    /// non-HttpOnly cookies of `url` in a context whose SiteForCookies is
    /// `site_for_cookies` (scheme, host).
    pub fn GetCookiesString(&self, url: &str, site_for_cookies: Option<(&str, &str)>) -> String {
        let Some(cookie_url) = CookieURL(url) else {
            return String::new();
        };
        let options = ScriptOptions(url, site_for_cookies);
        CanonicalCookie::BuildCookieLine(
            &self.cookie_store.GetCookieListWithOptions(&cookie_url, &options),
        )
    }

    /// RestrictedCookieManager::SetCookieFromString: CanonicalCookie::Create
    /// with a script source, then SetCanonicalCookie excluding HttpOnly.
    /// Returns whether the line was stored (or deleted a cookie).
    pub fn SetCookieFromString(
        &self,
        url: &str,
        site_for_cookies: Option<(&str, &str)>,
        cookie: &str,
    ) -> bool {
        let Some(cookie_url) = CookieURL(url) else {
            return false;
        };
        let Some(canonical) = CanonicalCookie::Create(
            &cookie_url,
            cookie,
            self.cookie_store.CurrentTime(),
            None,
            CookieSourceType::Script,
        ) else {
            return false;
        };
        let options = ScriptOptions(url, site_for_cookies);
        self.cookie_store
            .SetCanonicalCookie(canonical, &cookie_url, &options)
    }

    /// RestrictedCookieManager::CookiesEnabledFor: no cookie settings block
    /// first-party access in this store.
    pub fn CookiesEnabledFor(&self, url: &str) -> bool {
        CookieURL(url).is_some()
    }

    /// The store's version (the shared-memory version a CookieJar compares
    /// before asking again, cookie_jar.cc IPCNeeded).
    pub fn Version(&self) -> u64 {
        self.cookie_store.Version()
    }
}
