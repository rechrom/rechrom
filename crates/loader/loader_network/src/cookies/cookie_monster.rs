//! net/cookies/cookie_monster.cc: the in-memory cookie store. Cookies are
//! kept per key (the eTLD+1 of their domain); every access runs on the
//! caller's thread under the store's lock (the network service's cookie
//! sequence), so the HTTP transport's tasks and the Document's
//! RestrictedCookieManager see each other's writes immediately.

use super::canonical_cookie::CanonicalCookie;
use super::cookie_util;
use std::collections::HashMap;
use std::sync::Mutex;
use url::Url;

/// cookie_options.h SameSiteCookieContext::ContextType, in Chromium's order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum SameSiteCookieContext {
    CrossSite,
    SameSiteLaxMethodUnsafe,
    SameSiteLax,
    SameSiteStrict,
}

/// net/cookies/cookie_options.h: the options of one get or set.
#[derive(Clone, Copy, Debug)]
pub struct CookieOptions {
    /// Script accesses exclude HttpOnly cookies
    /// (CookieOptions::set_exclude_httponly).
    pub exclude_httponly: bool,
    pub same_site_cookie_context: SameSiteCookieContext,
}

impl CookieOptions {
    /// The options of an HTTP request or response
    /// (URLRequestHttpJob::CreateCookieOptions: include HttpOnly).
    pub fn ForHTTP(context: SameSiteCookieContext) -> Self {
        Self {
            exclude_httponly: false,
            same_site_cookie_context: context,
        }
    }
    /// The options of a script access (RestrictedCookieManager: exclude
    /// HttpOnly).
    pub fn ForScript(context: SameSiteCookieContext) -> Self {
        Self {
            exclude_httponly: true,
            same_site_cookie_context: context,
        }
    }
}

// cookie_monster.cc:229-232
const kDomainMaxCookies: usize = 180;
const kDomainPurgeCookies: usize = 30;
const kMaxCookies: usize = 3300;
const kPurgeCookies: usize = 300;

/// cookie_monster.cc:706-708 GetDefaultCookieableSchemes.
const kDefaultCookieableSchemes: [&str; 4] = ["http", "https", "ws", "wss"];

#[derive(Default)]
struct CookieMonsterState {
    /// CookieMonster::cookies_ (a multimap keyed by GetKey(domain)).
    cookies: HashMap<String, Vec<CanonicalCookie>>,
    /// The last creation time handed out, so creation times stay unique and
    /// ordered (CookieSorter's tie-break).
    last_time_seen: i64,
    /// The store's change version: services/network's shared-memory cookie
    /// version a CookieJar compares to reuse its last answer.
    version: u64,
}

/// net::CookieMonster.
#[derive(Default)]
pub struct CookieMonster {
    state: Mutex<CookieMonsterState>,
}

impl std::fmt::Debug for CookieMonster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CookieMonster").finish_non_exhaustive()
    }
}

impl CookieMonster {
    pub fn new() -> Self {
        Self::default()
    }

    fn Lock(&self) -> std::sync::MutexGuard<'_, CookieMonsterState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// cookie_monster.cc:2641-2649 GetKey.
    fn GetKey(domain: &str) -> String {
        let effective_domain = cookie_util::GetEffectiveDomain(kDefaultCookieableSchemes[0], domain);
        if effective_domain.is_empty() {
            return cookie_util::CookieDomainAsHost(domain).to_owned();
        }
        effective_domain
    }

    /// cookie_monster.cc:2651-2666 HasCookieableScheme.
    fn HasCookieableScheme(url: &Url) -> bool {
        kDefaultCookieableSchemes.contains(&url.scheme())
    }

    /// The store's change version (shared-memory version of
    /// RestrictedCookieManager, cookie_jar.cc IPCNeeded).
    pub fn Version(&self) -> u64 {
        self.Lock().version
    }

    /// A creation time later than every earlier one.
    pub fn CurrentTime(&self) -> i64 {
        let mut state = self.Lock();
        let now = cookie_util::Now().max(state.last_time_seen + 1);
        state.last_time_seen = now;
        now
    }

    /// cookie_monster.cc:720-728 CookieSorter: longest path first, then the
    /// oldest creation.
    fn CookieSorter(a: &CanonicalCookie, b: &CanonicalCookie) -> std::cmp::Ordering {
        b.Path()
            .len()
            .cmp(&a.Path().len())
            .then(a.CreationDate().cmp(&b.CreationDate()))
    }

    /// cookie_monster.cc:778-842 GetCookieListWithOptions with
    /// FindCookiesForRegistryControlledHost and FilterCookiesWithOptions:
    /// the included cookies of `url`, sorted, their access times updated.
    pub fn GetCookieListWithOptions(&self, url: &Url, options: &CookieOptions) -> Vec<CanonicalCookie> {
        if !Self::HasCookieableScheme(url) {
            return Vec::new();
        }
        let current = cookie_util::Now();
        let key = Self::GetKey(&cookie_util::UrlHost(url));
        let mut state = self.Lock();
        let mut deleted = false;
        let mut included = Vec::new();
        if let Some(cookies) = state.cookies.get_mut(&key) {
            // Expired cookies are deleted as they are found.
            let before = cookies.len();
            cookies.retain(|cookie| !cookie.IsExpired(current));
            deleted = cookies.len() != before;
            for cookie in cookies.iter_mut() {
                if !cookie.IncludeForRequestURL(url, options) {
                    continue;
                }
                // InternalUpdateCookieAccessTime (cookie_monster.cc:1940-1957).
                cookie.SetLastAccessDate(current);
                included.push(cookie.clone());
            }
            if cookies.is_empty() {
                state.cookies.remove(&key);
            }
        }
        if deleted {
            state.version += 1;
        }
        included.sort_by(Self::CookieSorter);
        included
    }

    /// cookie_monster.cc:1728-1875 SetCanonicalCookie with
    /// MaybeDeleteEquivalentCookieAndUpdateStatus (1489-1620). Returns
    /// whether the set was included.
    pub fn SetCanonicalCookie(
        &self,
        mut cc: CanonicalCookie,
        source_url: &Url,
        options: &CookieOptions,
    ) -> bool {
        let access_result = cc.IsSetPermittedInContext(source_url, options, &kDefaultCookieableSchemes);
        let key = Self::GetKey(cc.Domain());
        let creation_date = cc.CreationDate();
        let already_expired = cc.IsExpired(creation_date);
        let mut include = access_result.include;
        let mut state = self.Lock();
        state.last_time_seen = state.last_time_seen.max(creation_date);

        let cookies = state.cookies.entry(key.clone()).or_default();
        let mut deletion_candidate = None;
        for (index, existing) in cookies.iter().enumerate() {
            // "Leave Secure Cookies Alone": an insecure source never
            // replaces an equivalent Secure cookie.
            if existing.SecureAttribute()
                && !access_result.is_allowed_to_access_secure_cookies
                && cc.IsEquivalentForSecureCookieMatching(existing)
            {
                include = false;
            }
            if cc.IsEquivalent(existing) {
                // Script may not overwrite an HttpOnly cookie.
                if options.exclude_httponly && existing.IsHttpOnly() {
                    include = false;
                } else {
                    deletion_candidate = Some(index);
                }
            }
        }
        let mut changed = false;
        if let Some(index) = deletion_candidate {
            if cookies[index].Value() == cc.Value() {
                // An overwrite with the same value keeps the creation date.
                cc.SetCreationDate(cookies[index].CreationDate());
            }
            if include {
                cookies.remove(index);
                changed = true;
            }
        }
        if include {
            // Setting an expired cookie only deletes the equivalent one.
            if !already_expired {
                cookies.push(cc);
                changed = true;
            }
            Self::GarbageCollect(&mut state, creation_date, &key);
        }
        if state.cookies.get(&key).is_some_and(|cookies| cookies.is_empty()) {
            state.cookies.remove(&key);
        }
        if changed {
            state.version += 1;
        }
        include
    }

    /// cookie_monster.cc:2081-2260 GarbageCollect, without priority quotas:
    /// expired cookies of `key` go first; a key over kDomainMaxCookies, then
    /// the store over kMaxCookies, loses its least recently accessed cookies
    /// (non-Secure before Secure) down to the purge target.
    fn GarbageCollect(state: &mut CookieMonsterState, current: i64, key: &str) {
        if let Some(cookies) = state.cookies.get_mut(key) {
            cookies.retain(|cookie| !cookie.IsExpired(current));
            if cookies.len() > kDomainMaxCookies {
                let purge = cookies.len() - (kDomainMaxCookies - kDomainPurgeCookies);
                cookies.sort_by_key(|cookie| (cookie.SecureAttribute(), cookie.LastAccessDate()));
                cookies.drain(..purge);
            }
        }
        let total: usize = state.cookies.values().map(Vec::len).sum();
        if total > kMaxCookies {
            let mut all: Vec<(i64, String, usize)> = Vec::with_capacity(total);
            for (key, cookies) in &state.cookies {
                for (index, cookie) in cookies.iter().enumerate() {
                    all.push((cookie.LastAccessDate(), key.clone(), index));
                }
            }
            all.sort();
            let purge = total - (kMaxCookies - kPurgeCookies);
            let mut doomed: HashMap<String, Vec<usize>> = HashMap::new();
            for (_, key, index) in all.into_iter().take(purge) {
                doomed.entry(key).or_default().push(index);
            }
            for (key, mut indices) in doomed {
                indices.sort_unstable_by(|a, b| b.cmp(a));
                if let Some(cookies) = state.cookies.get_mut(&key) {
                    for index in indices {
                        cookies.remove(index);
                    }
                }
            }
            state.cookies.retain(|_, cookies| !cookies.is_empty());
        }
    }

    /// cookie_monster.cc:730-765 GetAllCookies (unexpired, sorted).
    pub fn GetAllCookies(&self) -> Vec<CanonicalCookie> {
        let current = cookie_util::Now();
        let state = self.Lock();
        let mut cookies: Vec<CanonicalCookie> = state
            .cookies
            .values()
            .flatten()
            .filter(|cookie| !cookie.IsExpired(current))
            .cloned()
            .collect();
        cookies.sort_by(Self::CookieSorter);
        cookies
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cookies::CookieSourceType;

    fn set(store: &CookieMonster, url: &str, line: &str, options: CookieOptions) -> bool {
        let url = Url::parse(url).unwrap();
        let Some(cookie) =
            CanonicalCookie::Create(&url, line, store.CurrentTime(), None, CookieSourceType::HTTP)
        else {
            return false;
        };
        store.SetCanonicalCookie(cookie, &url, &options)
    }

    fn line(store: &CookieMonster, url: &str, options: CookieOptions) -> String {
        let url = Url::parse(url).unwrap();
        CanonicalCookie::BuildCookieLine(&store.GetCookieListWithOptions(&url, &options))
    }

    #[test]
    fn stores_matches_and_hides_httponly_from_script() {
        let store = CookieMonster::new();
        let http = CookieOptions::ForHTTP(SameSiteCookieContext::SameSiteStrict);
        let script = CookieOptions::ForScript(SameSiteCookieContext::SameSiteStrict);
        assert!(set(&store, "https://www.example.com/a/b", "a=1; Domain=example.com; Path=/", http));
        assert!(set(&store, "https://www.example.com/a/b", "h=2; HttpOnly", http));
        assert!(set(&store, "https://www.example.com/a/b", "s=3; Secure; Path=/a", script));
        // Both /a paths sort before /, the older first.
        assert_eq!(line(&store, "https://www.example.com/a/c", http), "h=2; s=3; a=1");
        assert_eq!(line(&store, "https://www.example.com/a/c", script), "s=3; a=1");
        assert_eq!(line(&store, "http://www.example.com/a/c", http), "h=2; a=1");
        assert_eq!(line(&store, "https://other.example.com/", http), "a=1");
        // Script cannot overwrite an HttpOnly cookie; expiry deletes.
        assert!(!set(&store, "https://www.example.com/a/b", "h=x", script));
        assert!(set(&store, "https://www.example.com/", "a=1; Domain=example.com; Max-Age=0", script));
        assert_eq!(line(&store, "https://other.example.com/", http), "");
        // Cross-site requests omit Lax-by-default cookies.
        let cross = CookieOptions::ForHTTP(SameSiteCookieContext::CrossSite);
        assert_eq!(line(&store, "https://www.example.com/a/c", cross), "");
        assert!(!set(&store, "file:///tmp/x", "f=1", script));
    }
}
